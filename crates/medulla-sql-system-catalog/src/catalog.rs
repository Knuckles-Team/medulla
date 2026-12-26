//! Synthetic read-only Postgres system catalogs — `pg_catalog` + `information_schema`
//! (CONCEPT:MEDULLA-KG.query.route-create-view-create, extending the original `pg_catalog` supplement CONCEPT:MEDULLA-KG.query.datafusion).
//!
//! Real Postgres clients introspect the system catalogs on connect and while
//! reflecting: `psql`'s `\d`/`\dt`, psycopg/SQLAlchemy/JDBC/sqlx `SELECT ... FROM
//! information_schema.tables/columns`, and ORM bootstrap queries over
//! `pg_catalog.pg_class JOIN pg_catalog.pg_namespace`, `pg_attribute`, `pg_type`,
//! `pg_proc`, `pg_index`, calling `pg_catalog.pg_table_is_visible(oid)`,
//! `format_type(oid, typmod)`, `current_schema()`, `current_database()`, `version()`,
//! `obj_description(oid, catalog)`.
//!
//! The engine only physically stores `nodes`/`edges` + user tables + views + SQL
//! functions, so this module makes those introspection queries succeed against
//! SYNTHETIC catalogs derived FROM those live catalogs — a real client can connect,
//! reflect/inspect, then SELECT (a genuine drop-in).
//!
//! ## Approach (CONCEPT:MEDULLA-KG.query.route-create-view-create)
//! Everything is synthesized as read-only `MemTable`s registered into the SAME
//! `SessionContext` the `nodes`/`edges` query path builds, so a catalog query takes
//! the identical DataFusion execution path as any other read — there is no second SQL
//! engine, and every row is recomputed per query from the live relations.
//!
//!   * **`pg_catalog`** — `pg_class` (relations: `nodes`/`edges`/user tables →
//!     `relkind='r'`, views → `relkind='v'`), `pg_namespace` (schemas), `pg_attribute`
//!     (columns), `pg_type` (the pg type OIDs the pgwire shim already uses),
//!     `pg_index` (shaped, empty), `pg_proc` (the MEDULLA-118 SQL functions), `pg_database`,
//!     `pg_settings` (minimal).
//!   * **`information_schema`** — `tables`, `columns`, `schemata`, `views`, `routines`,
//!     `property_graphs`, `pg_element_tables`, `key_column_usage` (minimal), `table_constraints` (minimal). DataFusion's NATIVE
//!     `information_schema` is disabled in the exec builder because it cannot be extended
//!     with `routines`/`key_column_usage`/`table_constraints`; synthesizing the whole
//!     schema keeps it consistent with `pg_catalog` and in sync with the schema-on-read
//!     inference (`tables`/`columns` are rebuilt from the same live relations).
//!   * **catalog functions** — `version()`/`current_schema()`/`current_database()`/
//!     `current_user`/`session_user`, `pg_catalog.pg_table_is_visible(oid)`,
//!     `format_type(oid, typmod)`, `obj_description(...)`, and the `pg_get_*` reflect
//!     helpers, registered as scalar UDFs (NULL / sensible defaults where full fidelity
//!     isn't feasible).
//!
//! Everything here is READ-ONLY and never changes a real query's result.

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, BooleanArray, Float64Array, Int32Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use arrow::record_batch::RecordBatch;
use datafusion::catalog::{
    MemorySchemaProvider, SchemaProvider, TableFunctionArgs, TableFunctionImpl, TableProvider,
};
use datafusion::common::{Constraint, Constraints, ScalarValue};
use datafusion::datasource::MemTable;
use datafusion::error::Result as DfResult;
use datafusion::logical_expr::{
    ColumnarValue, ScalarUDF, ScalarUDFImpl, Signature, TypeSignature, Volatility,
};
use datafusion::prelude::SessionContext;

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use medulla_table_catalog::PropertyGraphCatalogRecord;
use medulla_table_catalog::SqlName;
use medulla_tables::index::SecondaryIndexSpec;
use medulla_tables::schema::{StoredFunction, TableSchema};

use super::catalog_constraints::{check_expr_sql, constraint_rows, ConstraintKind, ConstraintRow};

/// The OID we synthesize for the single user schema (`public`). Drivers only use OIDs
/// to JOIN catalog rows together, so a stable arbitrary value is sufficient.
const PUBLIC_NAMESPACE_OID: i32 = 2200;

/// The OID PostgreSQL assigns to `pg_class` itself. A catalog row's `tableoid`
/// names the catalog it came from, and `pg_dump` matches it against the
/// `regclass` resolution of the same name, so the two must agree.
const PG_CLASS_REL_OID: i32 = 1259;
/// `pg_catalog` schema OID (matches Postgres' fixed value).
const PG_CATALOG_NAMESPACE_OID: i32 = 11;
/// `information_schema` schema OID (arbitrary-but-stable, distinct from the others).
const INFO_SCHEMA_NAMESPACE_OID: i32 = 12;
/// Base OID for synthetic relations; each relation gets `BASE + index`.
const REL_OID_BASE: i32 = 16384;
/// Base OID for synthetic procedures (`pg_proc`); each function gets `BASE + index`.
const PROC_OID_BASE: i32 = 24576;
/// The `pg_proc.prolang` an engine-served function carries: the engine runs its
/// stored functions natively and the catalog holds no `pg_language` rows for a
/// dump client to resolve, so the column answers "no PostgreSQL language"
/// (MEDULLA-DURABLE-KERNEL-R035.2).
const PROC_LANG_NONE: i32 = 0;
/// The `pg_proc.proowner` an engine-served function carries: the bootstrap
/// superuser a fresh cluster's objects belong to — the owner `acldefault`
/// answers defaults for (MEDULLA-DURABLE-KERNEL-R035.2).
const PROC_OWNER_BOOTSTRAP: i32 = 10;
/// The single synthetic database's OID (`pg_database`).
const DATABASE_OID: i32 = 16400;

/// Postgres type OIDs (real pg values, so a driver that looks a column's type up in
/// `pg_type` resolves a sane type name). The four the engine actually emits reuse the
/// SAME OIDs the pgwire shim maps `PgColType` onto (`bool`/`int8`/`float8`/`text`).
const OID_BOOL: i32 = 16;
const OID_INT8: i32 = 20;
const OID_FLOAT8: i32 = 701;
const OID_TEXT: i32 = 25;

/// Postgres `relkind` of a synthesized relation (CONCEPT:MEDULLA-KG.query.route-create-view-create).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RelKind {
    /// Ordinary table (`nodes`, `edges`, a user `CREATE TABLE`) — `relkind='r'`.
    Table,
    /// A durable view (MEDULLA-072 `CREATE VIEW`) — `relkind='v'`.
    View,
}

impl RelKind {
    /// The single-char `pg_class.relkind` value.
    fn relkind(self) -> &'static str {
        match self {
            RelKind::Table => "r",
            RelKind::View => "v",
        }
    }
    /// The `information_schema.tables.table_type` value.
    fn table_type(self) -> &'static str {
        match self {
            RelKind::Table => "BASE TABLE",
            RelKind::View => "VIEW",
        }
    }
}

/// One column of a synthesized relation: its name, reported pg type OID, and 1-based
/// ordinal position.
struct CatalogColumn {
    name: String,
    type_oid: i32,
    ordinal: i32,
}

/// One queryable relation the catalog describes (CONCEPT:MEDULLA-KG.query.route-create-view-create): its name, assigned
/// OID, kind (table/view), and columns. Built from the live `nodes`/`edges`/user-table
/// Arrow schemas + the registered view providers, so the catalog always matches what a
/// SELECT actually returns.
struct CatalogRelation {
    name: String,
    oid: i32,
    kind: RelKind,
    columns: Vec<CatalogColumn>,
}

/// Map an Arrow `DataType` to the Postgres type OID the catalog reports for it,
/// matching the coarse wire mapping the pgwire shim uses (`PgColType`).
fn arrow_to_pg_oid(dt: &DataType) -> i32 {
    use DataType::*;
    match dt {
        Boolean => OID_BOOL,
        Int8 | Int16 | Int32 | Int64 | UInt8 | UInt16 | UInt32 | UInt64 => OID_INT8,
        Float16 | Float32 | Float64 => OID_FLOAT8,
        _ => OID_TEXT,
    }
}

/// The pg `typname` for a reported type OID (extended set so a driver that looks up any
/// common OID still resolves a name; the engine itself only emits the four coarse ones).
fn pg_typname(oid: i32) -> &'static str {
    match oid {
        OID_BOOL => "bool",
        21 => "int2",
        23 => "int4",
        OID_INT8 => "int8",
        26 => "oid",
        700 => "float4",
        OID_FLOAT8 => "float8",
        1043 => "varchar",
        1114 => "timestamp",
        17 => "bytea",
        19 => "name",
        1021 => "_float4",
        _ => "text",
    }
}

/// The `information_schema.columns.data_type` (SQL standard spelling) + `udt_name` for a
/// reported type OID. Where the engine's coarse mapping cannot distinguish (everything
/// non-numeric/bool collapses to `text`), a plausible standard name is returned.
fn oid_to_sql_type(oid: i32) -> (&'static str, &'static str) {
    match oid {
        OID_BOOL => ("boolean", "bool"),
        OID_INT8 => ("bigint", "int8"),
        OID_FLOAT8 => ("double precision", "float8"),
        _ => ("text", "text"),
    }
}

/// Map a declared SQL type spelling (from an MEDULLA-118 function's arg/return type) to a
/// reported pg type OID, for `pg_proc.prorettype`. Coarse; defaults to `text`.
fn sql_type_name_to_oid(name: &str) -> i32 {
    let base = name
        .split('(')
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "bool" | "boolean" => OID_BOOL,
        "int" | "int4" | "integer" | "smallint" | "int2" | "bigint" | "int8" | "long" => OID_INT8,
        "float" | "float4" | "real" | "double" | "float8" | "double precision" => OID_FLOAT8,
        _ => OID_TEXT,
    }
}

/// Collect the live relations (CONCEPT:MEDULLA-KG.query.route-create-view-create): `nodes`/`edges` + user tables as
/// `relkind='r'` tables, then each durable view as `relkind='v'`. A view's columns are
/// read back from its now-registered DataFusion provider (best-effort: a view that
/// failed to register is still listed, with no columns). OIDs are assigned densely from
/// [`REL_OID_BASE`] in a stable order so JOINs across the catalog resolve.
async fn collect_relations(
    ctx: &SessionContext,
    nodes_schema: &SchemaRef,
    edges_schema: &SchemaRef,
    user: &[(String, SchemaRef)],
    views: &[(String, String)],
) -> Vec<CatalogRelation> {
    let cols_of = |schema: &SchemaRef| -> Vec<CatalogColumn> {
        schema
            .fields()
            .iter()
            .enumerate()
            .map(|(i, f)| CatalogColumn {
                name: f.name().clone(),
                type_oid: arrow_to_pg_oid(f.data_type()),
                ordinal: i as i32 + 1,
            })
            .collect()
    };

    let mut rels: Vec<CatalogRelation> = Vec::new();
    let mut next_oid = REL_OID_BASE;
    let mut push = |name: String, kind: RelKind, columns: Vec<CatalogColumn>, rels: &mut Vec<_>| {
        rels.push(CatalogRelation {
            name,
            oid: next_oid,
            kind,
            columns,
        });
        next_oid += 1;
    };

    push(
        "nodes".to_string(),
        RelKind::Table,
        cols_of(nodes_schema),
        &mut rels,
    );
    push(
        "edges".to_string(),
        RelKind::Table,
        cols_of(edges_schema),
        &mut rels,
    );
    for (name, schema) in user {
        push(name.clone(), RelKind::Table, cols_of(schema), &mut rels);
    }
    for (name, _select) in views {
        // Read the view's real output columns from its registered provider.
        let columns = match ctx.table(name.as_str()).await {
            Ok(df) => df
                .schema()
                .fields()
                .iter()
                .enumerate()
                .map(|(i, f)| CatalogColumn {
                    name: f.name().clone(),
                    type_oid: arrow_to_pg_oid(f.data_type()),
                    ordinal: i as i32 + 1,
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        push(name.clone(), RelKind::View, columns, &mut rels);
    }
    rels
}

/// Base OID for `pg_constraint` rows; each constraint gets `BASE + index`.
const CONSTRAINT_OID_BASE: i32 = 32768;
/// Base OID for `pg_index` rows (`indexrelid`); each index gets `BASE + index`.
const INDEX_OID_BASE: i32 = 40960;
/// The synthetic database name `information_schema` rows report.
const CATALOG_NAME: &str = "medulla";

/// The OID of the relation named `name`, `0` (pg's "none") when it is not listed.
fn relation_oid(rels: &[CatalogRelation], name: &str) -> i32 {
    rels.iter().find(|r| r.name == name).map_or(0, |r| r.oid)
}

/// The 1-based `attnum` of `column` in relation `table`, `0` when it is not a column.
fn attribute_number(rels: &[CatalogRelation], table: &str, column: &str) -> i32 {
    rels.iter()
        .find(|r| r.name == table)
        .and_then(|r| r.columns.iter().find(|c| c.name == column))
        .map_or(0, |c| c.ordinal)
}

/// A pg `int2[]` literal (`{1,2}`), the text form of `conkey` / `confkey`.
fn int_array_literal(values: &[i32]) -> String {
    let inner: Vec<String> = values.iter().map(i32::to_string).collect();
    format!("{{{}}}", inner.join(","))
}

/// `pg_constraint`: one row per constraint of a user table, from the stored
/// `TableConstraint`s and column flags (MEDULLA-ENGINE-PARITY-R008.1).
fn pg_constraint_batch(
    rels: &[CatalogRelation],
    constraints: &[ConstraintRow],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("oid", DataType::Int32, false),
        Field::new("conname", DataType::Utf8, false),
        Field::new("connamespace", DataType::Int32, false),
        Field::new("contype", DataType::Utf8, false),
        Field::new("condeferrable", DataType::Boolean, false),
        Field::new("condeferred", DataType::Boolean, false),
        Field::new("conrelid", DataType::Int32, false),
        Field::new("contypid", DataType::Int32, false),
        Field::new("conindid", DataType::Int32, false),
        Field::new("confrelid", DataType::Int32, false),
        Field::new("confupdtype", DataType::Utf8, false),
        Field::new("confdeltype", DataType::Utf8, false),
        Field::new("confmatchtype", DataType::Utf8, false),
        Field::new("conkey", DataType::Utf8, false),
        Field::new("confkey", DataType::Utf8, false),
        // MEDULLA-DURABLE-KERNEL-R035.2: an engine constraint is local to its table
        // (no inherited constraints exist) and validated at creation — it can never
        // be added NOT VALID.
        Field::new("conislocal", DataType::Boolean, false),
        Field::new("convalidated", DataType::Boolean, false),
    ]));
    let n = constraints.len();
    let oids: Vec<i32> = (0..n as i32).map(|i| CONSTRAINT_OID_BASE + i).collect();
    let names: Vec<&str> = constraints.iter().map(|c| c.name.as_str()).collect();
    let kinds: Vec<&str> = constraints.iter().map(|c| c.kind.contype()).collect();
    let deferrable: Vec<bool> = constraints.iter().map(|c| c.deferrable).collect();
    let deferred: Vec<bool> = constraints.iter().map(|c| c.initially_deferred).collect();
    let rel_oids: Vec<i32> = constraints
        .iter()
        .map(|c| relation_oid(rels, &c.table))
        .collect();
    let foreign_oids: Vec<i32> = constraints
        .iter()
        .map(|c| {
            c.target
                .as_ref()
                .map_or(0, |t| relation_oid(rels, &t.table))
        })
        .collect();
    let update_types: Vec<&str> = constraints
        .iter()
        .map(|c| c.target.as_ref().map_or(" ", |t| t.on_update))
        .collect();
    let delete_types: Vec<&str> = constraints
        .iter()
        .map(|c| c.target.as_ref().map_or(" ", |t| t.on_delete))
        .collect();
    let match_types: Vec<&str> = constraints
        .iter()
        .map(|c| if c.target.is_some() { "s" } else { " " })
        .collect();
    let keys: Vec<String> = constraints
        .iter()
        .map(|c| {
            let numbers: Vec<i32> = c
                .columns
                .iter()
                .map(|col| attribute_number(rels, &c.table, col))
                .collect();
            int_array_literal(&numbers)
        })
        .collect();
    let foreign_keys: Vec<String> = constraints
        .iter()
        .map(|c| match &c.target {
            Some(t) => {
                let numbers: Vec<i32> = t
                    .columns
                    .iter()
                    .map(|col| attribute_number(rels, &t.table, col))
                    .collect();
                int_array_literal(&numbers)
            }
            None => int_array_literal(&[]),
        })
        .collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(oids)),
            Arc::new(StringArray::from(names)),
            Arc::new(Int32Array::from(vec![PUBLIC_NAMESPACE_OID; n])),
            Arc::new(StringArray::from(kinds)),
            Arc::new(BooleanArray::from(deferrable)),
            Arc::new(BooleanArray::from(deferred)),
            Arc::new(Int32Array::from(rel_oids)),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(foreign_oids)),
            Arc::new(StringArray::from(update_types)),
            Arc::new(StringArray::from(delete_types)),
            Arc::new(StringArray::from(match_types)),
            Arc::new(StringArray::from(keys)),
            Arc::new(StringArray::from(foreign_keys)),
            Arc::new(BooleanArray::from(vec![true; n])),
            Arc::new(BooleanArray::from(vec![true; n])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_constraint batch: {e}"))
}

/// `pg_index`: one row per ordinary secondary index (`SecondaryIndexSpec`) of a user
/// table (MEDULLA-ENGINE-PARITY-R008.1). `indkey` lists the 1-based column numbers,
/// `0` for an expression column, as pg does. An index whose table is not a listed
/// relation has no row.
fn pg_index_batch(
    rels: &[CatalogRelation],
    indexes: &[SecondaryIndexSpec],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("indexrelid", DataType::Int32, false),
        Field::new("indrelid", DataType::Int32, false),
        Field::new("indnatts", DataType::Int32, false),
        Field::new("indisunique", DataType::Boolean, false),
        Field::new("indisprimary", DataType::Boolean, false),
        Field::new("indisclustered", DataType::Boolean, false),
        Field::new("indkey", DataType::Utf8, false),
        // MEDULLA-DURABLE-KERNEL-R035.2: an engine index is always valid and ready
        // (it is built with the table, never concurrently), and every key column is a
        // plain key column — `indnkeyatts` equals `indnatts`.
        Field::new("indisvalid", DataType::Boolean, false),
        Field::new("indisready", DataType::Boolean, false),
        Field::new("indnkeyatts", DataType::Int32, false),
    ]));
    let listed: Vec<&SecondaryIndexSpec> = indexes
        .iter()
        .filter(|i| relation_oid(rels, &i.table) != 0)
        .collect();
    let n = listed.len();
    let index_oids: Vec<i32> = (0..n as i32).map(|i| INDEX_OID_BASE + i).collect();
    let rel_oids: Vec<i32> = listed
        .iter()
        .map(|i| relation_oid(rels, &i.table))
        .collect();
    let natts: Vec<i32> = listed.iter().map(|i| i.columns.len() as i32).collect();
    let unique: Vec<bool> = listed.iter().map(|i| i.unique).collect();
    let keys: Vec<String> = listed
        .iter()
        .map(|i| {
            let numbers: Vec<String> = i
                .columns
                .iter()
                .map(|c| {
                    let number = if c.expr.is_some() {
                        0
                    } else {
                        attribute_number(rels, &i.table, &c.name)
                    };
                    number.to_string()
                })
                .collect();
            numbers.join(" ")
        })
        .collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(index_oids)),
            Arc::new(Int32Array::from(rel_oids)),
            Arc::new(Int32Array::from(natts.clone())),
            Arc::new(BooleanArray::from(unique)),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(StringArray::from(keys)),
            Arc::new(BooleanArray::from(vec![true; n])),
            Arc::new(BooleanArray::from(vec![true; n])),
            Arc::new(Int32Array::from(natts)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_index batch: {e}"))
}

/// `information_schema.table_constraints`: one row per constraint of a user table.
fn info_table_constraints_batch(
    constraints: &[ConstraintRow],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("constraint_catalog", DataType::Utf8, false),
        Field::new("constraint_schema", DataType::Utf8, false),
        Field::new("constraint_name", DataType::Utf8, false),
        Field::new("table_catalog", DataType::Utf8, false),
        Field::new("table_schema", DataType::Utf8, false),
        Field::new("table_name", DataType::Utf8, false),
        Field::new("constraint_type", DataType::Utf8, false),
    ]));
    let n = constraints.len();
    let names: Vec<&str> = constraints.iter().map(|c| c.name.as_str()).collect();
    let tables: Vec<&str> = constraints.iter().map(|c| c.table.as_str()).collect();
    let kinds: Vec<&str> = constraints
        .iter()
        .map(|c| c.kind.constraint_type())
        .collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec![CATALOG_NAME; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(vec![CATALOG_NAME; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(tables)),
            Arc::new(StringArray::from(kinds)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.table_constraints batch: {e}"))
}

/// `information_schema.key_column_usage`: one row per key column of a primary key,
/// unique or foreign-key constraint, `ordinal_position` counted from 1. A `CHECK`
/// constraint has no key columns and no row.
fn info_key_column_usage_batch(
    constraints: &[ConstraintRow],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("constraint_catalog", DataType::Utf8, false),
        Field::new("constraint_schema", DataType::Utf8, false),
        Field::new("constraint_name", DataType::Utf8, false),
        Field::new("table_catalog", DataType::Utf8, false),
        Field::new("table_schema", DataType::Utf8, false),
        Field::new("table_name", DataType::Utf8, false),
        Field::new("column_name", DataType::Utf8, false),
        Field::new("ordinal_position", DataType::Int32, false),
    ]));
    let mut names: Vec<&str> = Vec::new();
    let mut tables: Vec<&str> = Vec::new();
    let mut columns: Vec<&str> = Vec::new();
    let mut positions: Vec<i32> = Vec::new();
    for constraint in constraints
        .iter()
        .filter(|c| c.kind != ConstraintKind::Check)
    {
        for (i, column) in constraint.columns.iter().enumerate() {
            names.push(constraint.name.as_str());
            tables.push(constraint.table.as_str());
            columns.push(column.as_str());
            positions.push(i as i32 + 1);
        }
    }
    let n = names.len();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec![CATALOG_NAME; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(vec![CATALOG_NAME; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(tables)),
            Arc::new(StringArray::from(columns)),
            Arc::new(Int32Array::from(positions)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.key_column_usage batch: {e}"))
}

/// The `pg_catalog` relations that are SHAPED but always empty: the engine has no
/// roles, extensions-as-catalog-rows, collations, descriptions, dependencies, enums,
/// range types, access methods, tablespaces or backend activity to list, but a tool
/// that introspects them must get a result set, not `42P01`. Any other absent catalog
/// relation keeps the normal `42P01` error.
fn shaped_empty_pg_catalog() -> Vec<(&'static str, Vec<(&'static str, DataType)>)> {
    vec![
        (
            "pg_extension",
            vec![
                ("tableoid", DataType::Int32),
                ("oid", DataType::Int32),
                ("extname", DataType::Utf8),
                ("extowner", DataType::Int32),
                ("extnamespace", DataType::Int32),
                ("extrelocatable", DataType::Boolean),
                ("extversion", DataType::Utf8),
                ("extconfig", DataType::Utf8),
                ("extcondition", DataType::Utf8),
            ],
        ),
        (
            "pg_collation",
            vec![
                ("oid", DataType::Int32),
                ("collname", DataType::Utf8),
                ("collnamespace", DataType::Int32),
                ("collowner", DataType::Int32),
                ("collprovider", DataType::Utf8),
                ("collisdeterministic", DataType::Boolean),
                ("collencoding", DataType::Int32),
                ("collcollate", DataType::Utf8),
                ("collctype", DataType::Utf8),
                ("colliculocale", DataType::Utf8),
                ("collicurules", DataType::Utf8),
                ("collversion", DataType::Utf8),
            ],
        ),
        (
            "pg_description",
            vec![
                ("objoid", DataType::Int32),
                ("classoid", DataType::Int32),
                ("objsubid", DataType::Int32),
                ("description", DataType::Utf8),
            ],
        ),
        (
            "pg_depend",
            vec![
                // `classid`/`refclassid` answer the dump client's
                // `d.classid = 'pg_catalog.pg_trigger'::pg_catalog.regclass` comparison
                // as text: the engine's planner has no untyped-literal coercion, and
                // the engine holds no dependency rows to resolve a regclass OID to.
                ("classid", DataType::Utf8),
                ("objid", DataType::Int32),
                ("objsubid", DataType::Int32),
                ("refclassid", DataType::Utf8),
                ("refobjid", DataType::Int32),
                ("refobjsubid", DataType::Int32),
                ("deptype", DataType::Utf8),
            ],
        ),
        (
            "pg_enum",
            vec![
                ("oid", DataType::Int32),
                ("enumtypid", DataType::Int32),
                ("enumsortorder", DataType::Float64),
                ("enumlabel", DataType::Utf8),
            ],
        ),
        (
            "pg_range",
            vec![
                ("rngtypid", DataType::Int32),
                ("rngsubtype", DataType::Int32),
                ("rngmultitypid", DataType::Int32),
                ("rngcollation", DataType::Int32),
                ("rngsubopc", DataType::Int32),
                ("rngcanonical", DataType::Int32),
                ("rngsubdiff", DataType::Int32),
            ],
        ),
        (
            "pg_am",
            vec![
                ("oid", DataType::Int32),
                ("amname", DataType::Utf8),
                ("amhandler", DataType::Utf8),
                ("amtype", DataType::Utf8),
            ],
        ),
        (
            "pg_tablespace",
            vec![
                ("oid", DataType::Int32),
                ("spcname", DataType::Utf8),
                ("spcowner", DataType::Int32),
                ("spcacl", DataType::Utf8),
                ("spcoptions", DataType::Utf8),
            ],
        ),
        // The engine holds no relation lock visible to SQL: writers serialize inside the
        // storage kernel, so `pg_locks` answers shaped and empty (MEDULLA-DURABLE-KERNEL-R035.3.1).
        (
            "pg_locks",
            vec![
                ("locktype", DataType::Utf8),
                ("database", DataType::Int32),
                ("relation", DataType::Int32),
                ("pid", DataType::Int32),
                ("mode", DataType::Utf8),
                ("granted", DataType::Boolean),
            ],
        ),
        // MEDULLA-DURABLE-KERNEL-R035.2: the remaining `pg_catalog` relations a dump
        // client reads while it reflects a plain two-table database. The engine holds
        // none of these objects (no operators, access-method internals, foreign keys
        // beyond what `pg_constraint` serves, no transforms, no text-search objects,
        // no publications, no subscriptions, no large objects, no security labels, no
        // extended statistics), so each answers shaped and empty: a query against it
        // plans and returns zero rows instead of `42P01`. The column sets are the ones
        // the real catalog carries, so a client that selects any of them resolves.
        (
            "pg_aggregate",
            vec![
                ("oid", DataType::Int32),
                ("aggfnoid", DataType::Int32),
                ("aggkind", DataType::Utf8),
                ("aggnumdirectargs", DataType::Int32),
                ("aggtransfn", DataType::Int32),
                ("aggfinalfn", DataType::Int32),
                ("aggcombinefn", DataType::Int32),
                ("aggserialfn", DataType::Int32),
                ("aggdeserialfn", DataType::Int32),
                ("aggtranstype", DataType::Int32),
                ("aggtransspace", DataType::Int32),
                ("agginitval", DataType::Utf8),
                ("aggmtransfn", DataType::Int32),
                ("aggminvtransfn", DataType::Int32),
                ("aggmfinalfn", DataType::Int32),
                ("aggfinalextra", DataType::Boolean),
                ("aggmfinalextra", DataType::Boolean),
                ("aggsortop", DataType::Int32),
                ("aggfinalmodify", DataType::Utf8),
                ("aggmfinalmodify", DataType::Utf8),
                ("aggmtranstype", DataType::Int32),
                ("aggmtransspace", DataType::Int32),
                ("aggminitval", DataType::Utf8),
            ],
        ),
        (
            "pg_amop",
            vec![
                ("oid", DataType::Int32),
                ("amopfamily", DataType::Int32),
                ("amoplefttype", DataType::Int32),
                ("amoprighttype", DataType::Int32),
                ("amopstrategy", DataType::Int32),
                ("amopopr", DataType::Int32),
                ("amoppurpose", DataType::Utf8),
                ("amopsortfamily", DataType::Int32),
                ("amopmethod", DataType::Int32),
            ],
        ),
        (
            "pg_amproc",
            vec![
                ("oid", DataType::Int32),
                ("amprocnum", DataType::Int32),
                ("amproc", DataType::Int32),
                ("amproclefttype", DataType::Int32),
                ("amprocrighttype", DataType::Int32),
                ("amprocfamily", DataType::Int32),
            ],
        ),
        (
            "pg_cast",
            vec![
                ("oid", DataType::Int32),
                ("castsource", DataType::Int32),
                ("casttarget", DataType::Int32),
                ("castfunc", DataType::Int32),
                ("castcontext", DataType::Utf8),
                ("castmethod", DataType::Utf8),
            ],
        ),
        (
            "pg_conversion",
            vec![
                ("oid", DataType::Int32),
                ("conname", DataType::Utf8),
                ("connamespace", DataType::Int32),
                ("conowner", DataType::Int32),
                ("conforencoding", DataType::Int32),
                ("contoencoding", DataType::Int32),
                ("conproc", DataType::Int32),
                ("condefault", DataType::Boolean),
            ],
        ),
        (
            "pg_db_role_setting",
            vec![
                ("setdatabase", DataType::Int32),
                ("setrole", DataType::Int32),
                (
                    "setconfig",
                    DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
                ),
            ],
        ),
        (
            "pg_default_acl",
            vec![
                ("oid", DataType::Int32),
                ("defaclrole", DataType::Int32),
                ("defaclnamespace", DataType::Int32),
                ("defaclobjtype", DataType::Utf8),
                ("defaclacl", DataType::Utf8),
            ],
        ),
        (
            "pg_event_trigger",
            vec![
                ("oid", DataType::Int32),
                ("evtname", DataType::Utf8),
                ("evtevent", DataType::Utf8),
                ("evtowner", DataType::Int32),
                ("evtfoid", DataType::Int32),
                ("evtenabled", DataType::Utf8),
                (
                    "evttags",
                    DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
                ),
            ],
        ),
        (
            "pg_foreign_data_wrapper",
            vec![
                ("oid", DataType::Int32),
                ("fdwname", DataType::Utf8),
                ("fdwowner", DataType::Int32),
                ("fdwhandler", DataType::Int32),
                ("fdwvalidator", DataType::Int32),
                ("fdwacl", DataType::Utf8),
                (
                    "fdwoptions",
                    DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
                ),
            ],
        ),
        (
            "pg_foreign_server",
            vec![
                ("oid", DataType::Int32),
                ("srvname", DataType::Utf8),
                ("srvowner", DataType::Int32),
                ("srvfdw", DataType::Int32),
                ("srvtype", DataType::Utf8),
                ("srvversion", DataType::Utf8),
                ("srvacl", DataType::Utf8),
                (
                    "srvoptions",
                    DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
                ),
            ],
        ),
        (
            "pg_foreign_table",
            vec![
                ("oid", DataType::Int32),
                ("ftrelid", DataType::Int32),
                ("ftserver", DataType::Int32),
                (
                    "ftoptions",
                    DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
                ),
            ],
        ),
        (
            "pg_inherits",
            vec![
                ("inhrelid", DataType::Int32),
                ("inhparent", DataType::Int32),
                ("inhseqno", DataType::Int32),
                ("inhdetachpending", DataType::Boolean),
            ],
        ),
        (
            "pg_init_privs",
            vec![
                ("objoid", DataType::Int32),
                // Text for the same reason as `pg_depend.classid`: the dump client
                // compares it against `'pg_catalog.pg_class'::pg_catalog.regclass`.
                ("classoid", DataType::Utf8),
                ("objsubid", DataType::Int32),
                ("privtype", DataType::Utf8),
                ("initprivs", DataType::Utf8),
            ],
        ),
        (
            "pg_language",
            vec![
                ("oid", DataType::Int32),
                ("lanname", DataType::Utf8),
                ("lanowner", DataType::Int32),
                ("lanispl", DataType::Boolean),
                ("lanpltrusted", DataType::Boolean),
                ("lanplcallfoid", DataType::Int32),
                ("laninline", DataType::Int32),
                ("lanvalidator", DataType::Int32),
                ("lanacl", DataType::Utf8),
            ],
        ),
        (
            "pg_largeobject",
            vec![
                ("loid", DataType::Int32),
                ("pageno", DataType::Int32),
                ("data", DataType::LargeBinary),
            ],
        ),
        (
            "pg_largeobject_metadata",
            vec![
                ("oid", DataType::Int32),
                ("lomowner", DataType::Int32),
                ("lomacl", DataType::Utf8),
            ],
        ),
        (
            "pg_opclass",
            vec![
                ("oid", DataType::Int32),
                ("opcname", DataType::Utf8),
                ("opcnamespace", DataType::Int32),
                ("opcowner", DataType::Int32),
                ("opcfamily", DataType::Int32),
                ("opcintype", DataType::Int32),
                ("opcdefault", DataType::Boolean),
                ("opckeytype", DataType::Int32),
                ("opcmethod", DataType::Int32),
            ],
        ),
        (
            "pg_operator",
            vec![
                ("oid", DataType::Int32),
                ("oprname", DataType::Utf8),
                ("oprnamespace", DataType::Int32),
                ("oprowner", DataType::Int32),
                ("oprkind", DataType::Utf8),
                ("oprleft", DataType::Int32),
                ("oprright", DataType::Int32),
                ("oprcode", DataType::Int32),
                ("oprcom", DataType::Int32),
                ("oprnegate", DataType::Int32),
                ("oprrest", DataType::Int32),
                ("oprjoin", DataType::Int32),
                ("oprcanmerge", DataType::Boolean),
                ("oprcanhash", DataType::Boolean),
            ],
        ),
        (
            "pg_opfamily",
            vec![
                ("oid", DataType::Int32),
                ("opfname", DataType::Utf8),
                ("opfnamespace", DataType::Int32),
                ("opfowner", DataType::Int32),
                ("opfmethod", DataType::Int32),
            ],
        ),
        (
            "pg_partitioned_table",
            vec![
                ("partrelid", DataType::Int32),
                ("partstrat", DataType::Utf8),
                ("partnatts", DataType::Int32),
                ("partdefid", DataType::Int32),
                (
                    "partattrs",
                    DataType::List(Arc::new(Field::new("item", DataType::Int32, true))),
                ),
                (
                    "partclass",
                    DataType::List(Arc::new(Field::new("item", DataType::Int32, true))),
                ),
                (
                    "partcollation",
                    DataType::List(Arc::new(Field::new("item", DataType::Int32, true))),
                ),
                ("partexprs", DataType::Utf8),
            ],
        ),
        (
            "pg_policy",
            vec![
                ("oid", DataType::Int32),
                ("polrelid", DataType::Int32),
                ("polname", DataType::Utf8),
                ("polpermissive", DataType::Utf8),
                ("polcmd", DataType::Utf8),
                (
                    "polroles",
                    DataType::List(Arc::new(Field::new("item", DataType::Int32, true))),
                ),
                ("polqual", DataType::Utf8),
                ("polwithcheck", DataType::Utf8),
            ],
        ),
        (
            "pg_publication",
            vec![
                ("oid", DataType::Int32),
                ("pubname", DataType::Utf8),
                ("pubowner", DataType::Int32),
                ("puballtables", DataType::Boolean),
                ("pubinsert", DataType::Boolean),
                ("pubupdate", DataType::Boolean),
                ("pubdelete", DataType::Boolean),
                ("pubtruncate", DataType::Boolean),
                ("pubviaroot", DataType::Boolean),
            ],
        ),
        (
            "pg_publication_namespace",
            vec![
                ("oid", DataType::Int32),
                ("pnpubid", DataType::Int32),
                ("pnnspid", DataType::Int32),
            ],
        ),
        (
            "pg_publication_rel",
            vec![
                ("oid", DataType::Int32),
                ("prpubid", DataType::Int32),
                ("prrelid", DataType::Int32),
                ("prqual", DataType::Utf8),
                // The published column list, shaped like the real `int2[]`: the dump
                // client reads it with `unnest`/list indexing, so a scalar spelling
                // would not plan.
                (
                    "prattrs",
                    DataType::List(Arc::new(Field::new("item", DataType::Int32, true))),
                ),
            ],
        ),
        (
            "pg_rewrite",
            vec![
                ("oid", DataType::Int32),
                ("rulename", DataType::Utf8),
                ("ev_class", DataType::Int32),
                ("ev_type", DataType::Utf8),
                ("is_instead", DataType::Boolean),
                ("ev_enabled", DataType::Utf8),
                ("ev_qual", DataType::Utf8),
                ("ev_action", DataType::Utf8),
            ],
        ),
        (
            "pg_seclabels",
            vec![
                ("label", DataType::Utf8),
                ("provider", DataType::Utf8),
                ("classoid", DataType::Int32),
                ("objoid", DataType::Int32),
                ("objsubid", DataType::Int32),
            ],
        ),
        (
            "pg_sequence",
            vec![
                ("seqrelid", DataType::Int32),
                ("seqtypid", DataType::Int32),
                ("seqstart", DataType::Int64),
                ("seqincrement", DataType::Int64),
                ("seqmax", DataType::Int64),
                ("seqmin", DataType::Int64),
                ("seqcache", DataType::Int64),
                ("seqcycle", DataType::Boolean),
                ("seqoid", DataType::Int32),
            ],
        ),
        (
            "pg_shseclabel",
            vec![
                // Text for the same reason as `pg_depend.classid`, and `objoid`
                // answers the client's `objoid = '<oid>'` literal the same way.
                ("classoid", DataType::Utf8),
                ("objoid", DataType::Utf8),
                ("objsubid", DataType::Int32),
                ("provider", DataType::Utf8),
                ("label", DataType::Utf8),
            ],
        ),
        (
            "pg_statistic_ext",
            vec![
                ("oid", DataType::Int32),
                ("stxname", DataType::Utf8),
                ("stxnamespace", DataType::Int32),
                ("stxowner", DataType::Int32),
                ("stxrelid", DataType::Int32),
                ("stxstattarget", DataType::Int32),
                ("stxkeys", DataType::Utf8),
                ("stxkind", DataType::Utf8),
                ("stxexprs", DataType::Utf8),
                ("stxndistinct", DataType::Utf8),
                ("stxdependencies", DataType::Utf8),
            ],
        ),
        (
            "pg_subscription",
            vec![
                ("oid", DataType::Int32),
                ("subdbid", DataType::Int32),
                ("subname", DataType::Utf8),
                ("subowner", DataType::Int32),
                ("subenabled", DataType::Boolean),
                ("subslotname", DataType::Utf8),
                ("subpublications", DataType::Utf8),
                ("subbinary", DataType::Boolean),
                ("substream", DataType::Utf8),
                ("subtwophasestate", DataType::Utf8),
                ("subdisableonerr", DataType::Boolean),
                ("subpasswordrequired", DataType::Boolean),
                ("subrunasowner", DataType::Boolean),
                ("subfailover", DataType::Boolean),
                ("subconninfo", DataType::Utf8),
                ("subsynccommit", DataType::Utf8),
                ("suborigin", DataType::Utf8),
                ("subskiplsn", DataType::Utf8),
            ],
        ),
        (
            "pg_transform",
            vec![
                ("oid", DataType::Int32),
                ("trftype", DataType::Int32),
                ("trflang", DataType::Int32),
                ("trffromsql", DataType::Int32),
                ("trftosql", DataType::Int32),
            ],
        ),
        (
            "pg_trigger",
            vec![
                ("oid", DataType::Int32),
                ("tgrelid", DataType::Int32),
                ("tgname", DataType::Utf8),
                ("tgparentid", DataType::Int32),
                ("tgisinternal", DataType::Boolean),
                ("tgtype", DataType::Int32),
                ("tgenabled", DataType::Utf8),
                ("tgisconstraint", DataType::Boolean),
                ("tgdeferrable", DataType::Boolean),
                ("tginitdeferred", DataType::Boolean),
                ("tgnargs", DataType::Int32),
                ("tgattr", DataType::Utf8),
                ("tgargs", DataType::Utf8),
                ("tgqual", DataType::Utf8),
                ("tgtransitionrels", DataType::Utf8),
                ("tgconstrrelid", DataType::Int32),
                ("tgconstrindid", DataType::Int32),
                ("tgconstraint", DataType::Int32),
                ("tgfoid", DataType::Int32),
            ],
        ),
        (
            "pg_ts_config",
            vec![
                ("oid", DataType::Int32),
                ("cfgname", DataType::Utf8),
                ("cfgnamespace", DataType::Int32),
                ("cfgowner", DataType::Int32),
                ("cfgparser", DataType::Int32),
            ],
        ),
        (
            "pg_ts_config_map",
            vec![
                ("mapcfg", DataType::Int32),
                ("maptokentype", DataType::Int32),
                ("mapseqno", DataType::Int32),
                ("mapdict", DataType::Int32),
            ],
        ),
        (
            "pg_ts_dict",
            vec![
                ("oid", DataType::Int32),
                ("dictname", DataType::Utf8),
                ("dictnamespace", DataType::Int32),
                ("dictowner", DataType::Int32),
                ("dicttemplate", DataType::Int32),
                ("dictinitoption", DataType::Utf8),
            ],
        ),
        (
            "pg_ts_parser",
            vec![
                ("oid", DataType::Int32),
                ("prsname", DataType::Utf8),
                ("prsnamespace", DataType::Int32),
                ("prsstart", DataType::Int32),
                ("prstoken", DataType::Int32),
                ("prsend", DataType::Int32),
                ("prsheadline", DataType::Int32),
                ("prslextype", DataType::Int32),
            ],
        ),
        (
            "pg_ts_template",
            vec![
                ("oid", DataType::Int32),
                ("tmplname", DataType::Utf8),
                ("tmplnamespace", DataType::Int32),
                ("tmplinit", DataType::Int32),
                ("tmpllexize", DataType::Int32),
            ],
        ),
        (
            "pg_user_mappings",
            vec![
                ("umid", DataType::Int32),
                ("umuser", DataType::Int32),
                ("umserver", DataType::Int32),
                ("srvid", DataType::Int32),
                ("usename", DataType::Utf8),
                (
                    "umoptions",
                    DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
                ),
            ],
        ),
    ]
}

/// What a session is doing, rendered as `pg_stat_activity.state` does. The
/// catalog's `pg_stat_activity` rows carry it (MEDULLA-CONTRACT-R063): the
/// three words are the closed vocabulary of a backend session, so the row
/// types the word instead of carrying it as an open string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityState {
    /// The session runs no statement and is outside a transaction.
    Idle,
    /// The session's statement is running.
    Active,
    /// The session runs no statement but a transaction is open.
    IdleInTransaction,
}

impl ActivityState {
    /// The `pg_stat_activity.state` text of this state.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Active => "active",
            Self::IdleInTransaction => "idle in transaction",
        }
    }

    /// The state this state moves to under `event`: the guard fact is whether the
    /// session is inside a transaction, which picks the idle the statement ends in.
    /// The typed refusal names the machine, the state and the event.
    pub fn apply(
        self,
        event: ActivityEvent,
        in_transaction: bool,
    ) -> Result<ActivityState, TransitionRefused> {
        transition(&ACTIVITY_MACHINE, self, event, |guard| {
            guard == in_transaction
        })
        .map(|edge| edge.to)
    }
}

impl MachineState for ActivityState {
    fn stored(self) -> &'static str {
        self.as_str()
    }
}

/// The statement event of a session: it starts or ends one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityEvent {
    /// The session begins a statement.
    StatementStart,
    /// The session's statement ends.
    StatementEnd,
}

impl MachineEvent for ActivityEvent {
    fn name(self) -> &'static str {
        match self {
            Self::StatementStart => "statement_start",
            Self::StatementEnd => "statement_end",
        }
    }
}

/// The `pg_stat_activity` session lifecycle (MEDULLA-DURABLE-KERNEL-R035.3.2):
/// a session is idle, active while its statement runs, or idle in transaction.
/// The guard fact is whether the session is inside a transaction: the two
/// statement-end edges split on it, every other edge is unguarded.
pub const ACTIVITY_MACHINE: MachineDef<ActivityState, ActivityEvent, bool> = MachineDef {
    name: "activity_session",
    states: &[
        ActivityState::Idle,
        ActivityState::Active,
        ActivityState::IdleInTransaction,
    ],
    initial: ActivityState::Idle,
    terminals: &[],
    events: &[ActivityEvent::StatementStart, ActivityEvent::StatementEnd],
    guards: &[false, true],
    edges: &[
        Edge {
            id: "AS01",
            from: ActivityState::Idle,
            event: ActivityEvent::StatementStart,
            guard: None,
            to: ActivityState::Active,
        },
        Edge {
            id: "AS02",
            from: ActivityState::IdleInTransaction,
            event: ActivityEvent::StatementStart,
            guard: None,
            to: ActivityState::Active,
        },
        Edge {
            id: "AS03",
            from: ActivityState::Active,
            event: ActivityEvent::StatementEnd,
            guard: Some(false),
            to: ActivityState::Idle,
        },
        Edge {
            id: "AS04",
            from: ActivityState::Active,
            event: ActivityEvent::StatementEnd,
            guard: Some(true),
            to: ActivityState::IdleInTransaction,
        },
    ],
};

/// One backend session as the catalog's `pg_stat_activity` and `pg_stat_database`
/// views see it (MEDULLA-DURABLE-KERNEL-R035.3.1). The caller supplies the rows,
/// already filtered to what the caller may see; this crate does no authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PgStatActivityRow {
    /// The backend key pid of the session.
    pub pid: i32,
    /// The tenant the session belongs to.
    pub tenant: String,
    /// The principal the session runs as: `usename`.
    pub principal: String,
    /// The graph the session is bound to: `datname`.
    pub graph: String,
    /// What the session is doing: `idle`, `active` or `idle in transaction`.
    pub state: ActivityState,
    /// Unix milliseconds of the current statement's start: `backend_start`.
    pub query_start_ms: i64,
    /// The text of the current or last statement: `query`.
    pub query: String,
}

/// The relations a write must never name: they are answered from engine state, not stored.
const READ_ONLY_CATALOG_VIEWS: [&str; 3] = ["pg_stat_activity", "pg_stat_database", "pg_locks"];

/// Refuse an `INSERT`, `UPDATE` or `DELETE` naming `pg_stat_activity`,
/// `pg_stat_database` or `pg_locks`, with the `READ_ONLY_CATALOG_VIEW` prefix the
/// wire maps to SQLSTATE `42809`. Any other statement passes. Pure.
pub fn refuse_catalog_view_write(sql: &str) -> Result<(), String> {
    let lowered = sql.trim_start().to_ascii_lowercase();
    let rest = if let Some(rest) = lowered.strip_prefix("insert") {
        rest.trim_start().strip_prefix("into")
    } else if let Some(rest) = lowered.strip_prefix("update") {
        Some(rest)
    } else if let Some(rest) = lowered.strip_prefix("delete") {
        rest.trim_start().strip_prefix("from")
    } else {
        None
    };
    let Some(rest) = rest else {
        return Ok(());
    };
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("only").map_or(rest, |after| {
        if after.starts_with(char::is_whitespace) {
            after.trim_start()
        } else {
            rest
        }
    });
    let target = rest
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ';' | ','))
        .next()
        .unwrap_or("");
    let segments: Vec<&str> = target.split('.').map(|s| s.trim_matches('"')).collect();
    let relation = segments.last().copied().unwrap_or("");
    let schema_ok = match segments.len() {
        1 => true,
        2 => segments[0] == "pg_catalog",
        _ => false,
    };
    if schema_ok && READ_ONLY_CATALOG_VIEWS.contains(&relation) {
        return Err(format!(
            "READ_ONLY_CATALOG_VIEW: pg_catalog.{relation} is a read-only catalog view"
        ));
    }
    Ok(())
}

/// Whether `sql` may read the session views. Session state moves without a catalog
/// write, so such a statement never uses a cached context. Over-approximates on
/// purpose: a false positive only skips the cache.
pub fn reads_session_views(sql: &str) -> bool {
    let lowered = sql.to_ascii_lowercase();
    lowered.contains("pg_stat_activity") || lowered.contains("pg_stat_database")
}

/// RFC 3339 UTC text of Unix milliseconds, to the millisecond.
fn rfc3339_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (hour, minute, second) = (rem / 3600, rem % 3600 / 60, rem % 60);
    // Civil date from days since 1970-01-01 (proleptic Gregorian).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// `pg_catalog.pg_stat_activity`: one row per supplied session, with the nine
/// columns the shaped relation always had.
fn pg_stat_activity_batch(
    sessions: &[PgStatActivityRow],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("datid", DataType::Int32, false),
        Field::new("datname", DataType::Utf8, false),
        Field::new("pid", DataType::Int32, false),
        Field::new("usename", DataType::Utf8, false),
        Field::new("application_name", DataType::Utf8, false),
        Field::new("client_addr", DataType::Utf8, false),
        Field::new("backend_start", DataType::Utf8, false),
        Field::new("state", DataType::Utf8, false),
        Field::new("query", DataType::Utf8, false),
    ]));
    let n = sessions.len();
    let starts: Vec<String> = sessions
        .iter()
        .map(|row| rfc3339_utc(row.query_start_ms))
        .collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(vec![DATABASE_OID; n])),
            Arc::new(StringArray::from(
                sessions
                    .iter()
                    .map(|r| r.graph.as_str())
                    .collect::<Vec<_>>(),
            )),
            Arc::new(Int32Array::from(
                sessions.iter().map(|r| r.pid).collect::<Vec<_>>(),
            )),
            Arc::new(StringArray::from(
                sessions
                    .iter()
                    .map(|r| r.principal.as_str())
                    .collect::<Vec<_>>(),
            )),
            Arc::new(StringArray::from(vec![""; n])),
            Arc::new(StringArray::from(vec![""; n])),
            Arc::new(StringArray::from(
                starts.iter().map(String::as_str).collect::<Vec<_>>(),
            )),
            Arc::new(StringArray::from(
                sessions
                    .iter()
                    .map(|r| r.state.as_str())
                    .collect::<Vec<_>>(),
            )),
            Arc::new(StringArray::from(
                sessions
                    .iter()
                    .map(|r| r.query.as_str())
                    .collect::<Vec<_>>(),
            )),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_stat_activity batch: {e}"))
}

/// `pg_catalog.pg_stat_database`: one row per distinct graph among the supplied
/// sessions, with the number of those sessions in `numbackends`.
fn pg_stat_database_batch(
    sessions: &[PgStatActivityRow],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("datid", DataType::Int32, false),
        Field::new("datname", DataType::Utf8, false),
        Field::new("numbackends", DataType::Int32, false),
    ]));
    let mut per_graph: std::collections::BTreeMap<&str, i32> = std::collections::BTreeMap::new();
    for row in sessions {
        let count = per_graph.entry(row.graph.as_str()).or_insert(0);
        *count = count.saturating_add(1);
    }
    let n = per_graph.len();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(vec![DATABASE_OID; n])),
            Arc::new(StringArray::from(
                per_graph.keys().copied().collect::<Vec<_>>(),
            )),
            Arc::new(Int32Array::from(
                per_graph.values().copied().collect::<Vec<_>>(),
            )),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_stat_database batch: {e}"))
}

/// A catalog relation that is SHAPED but always empty: the column list is the whole
/// payload, and the zero-row batch is the same construction for every one of them.
fn empty_catalog_batch(
    what: &str,
    columns: &[(&str, DataType)],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(
        columns
            .iter()
            .map(|(name, ty)| Field::new(*name, ty.clone(), false))
            .collect::<Vec<_>>(),
    ));
    let arrays = columns
        .iter()
        .map(|(_, ty)| arrow::array::new_empty_array(ty))
        .collect::<Vec<_>>();
    RecordBatch::try_new(schema.clone(), arrays)
        .map(|b| (schema, b))
        .map_err(|e| format!("{what} batch: {e}"))
}

// ── pg_catalog tables ─────────────────────────────────────────────────────────

/// `pg_namespace`: one row per schema (`public`, `pg_catalog`, `information_schema`).
/// `nspacl` stays NULL: the engine holds no per-schema access list, so every
/// namespace answers the empty ACL, which is what `acldefault` answers too.
fn pg_namespace_batch() -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("oid", DataType::Int32, false),
        Field::new("nspname", DataType::Utf8, false),
        Field::new("nspowner", DataType::Int32, false),
        Field::new("nspacl", DataType::Utf8, true),
    ]));
    let oids = Int32Array::from(vec![
        PUBLIC_NAMESPACE_OID,
        PG_CATALOG_NAMESPACE_OID,
        INFO_SCHEMA_NAMESPACE_OID,
    ]);
    let names = StringArray::from(vec!["public", "pg_catalog", "information_schema"]);
    let owners = Int32Array::from(vec![10, 10, 10]);
    let acls = StringArray::from(vec![None::<&str>; 3]);
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(oids),
            Arc::new(names),
            Arc::new(owners),
            Arc::new(acls),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_namespace batch: {e}"))
}

/// `pg_roles`: the one role the engine serves — `postgres`, OID 10, the superuser
/// every catalog owner column (`relowner`, `nspowner`, `datdba`) already names. A dump
/// client builds its role map from this relation and refuses an owner OID it cannot
/// resolve (MEDULLA-DURABLE-KERNEL-R035.2); the engine holds no other role, so the
/// relation carries exactly this one row. `rolpassword`/`rolvaliduntil` stay NULL: the
/// engine stores no password hash in the catalog.
fn pg_roles_batch() -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("oid", DataType::Int32, false),
        Field::new("rolname", DataType::Utf8, false),
        Field::new("rolsuper", DataType::Boolean, false),
        Field::new("rolinherit", DataType::Boolean, false),
        Field::new("rolcreaterole", DataType::Boolean, false),
        Field::new("rolcreatedb", DataType::Boolean, false),
        Field::new("rolcanlogin", DataType::Boolean, false),
        Field::new("rolreplication", DataType::Boolean, false),
        Field::new("rolbypassrls", DataType::Boolean, false),
        Field::new("rolconnlimit", DataType::Int32, false),
        Field::new("rolpassword", DataType::Utf8, true),
        Field::new("rolvaliduntil", DataType::Utf8, true),
    ]));
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(vec![10])),
            Arc::new(StringArray::from(vec!["postgres"])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(Int32Array::from(vec![-1])),
            Arc::new(StringArray::from(vec![None::<&str>])),
            Arc::new(StringArray::from(vec![None::<&str>])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_roles batch: {e}"))
}

/// `pg_class`: one row per queryable relation. `relkind` is `'r'` for a table and `'v'`
/// for a view; `relnamespace` points at the `public` schema OID.
fn pg_class_batch(rels: &[CatalogRelation]) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("oid", DataType::Int32, false),
        Field::new("relname", DataType::Utf8, false),
        Field::new("relnamespace", DataType::Int32, false),
        Field::new("relkind", DataType::Utf8, false),
        Field::new("relam", DataType::Int32, false),
        Field::new("reltuples", DataType::Float64, false),
        Field::new("relnatts", DataType::Int32, false),
        Field::new("relhasindex", DataType::Boolean, false),
        Field::new("relpersistence", DataType::Utf8, false),
        Field::new("relowner", DataType::Int32, false),
        Field::new("reltablespace", DataType::Int32, false),
        // MEDULLA-DURABLE-KERNEL-R035.2: the columns `pg_dump` reads when it
        // reflects a table. The engine keeps none of these facts, so each
        // answers the value a plain owned table carries: no checks, no rules,
        // no triggers, no toast, no partitions, no ACL, no frozen-xid history.
        Field::new("tableoid", DataType::Int32, false),
        Field::new("reltype", DataType::Int32, false),
        Field::new("relchecks", DataType::Int32, false),
        Field::new("relhasrules", DataType::Boolean, false),
        Field::new("relpages", DataType::Int32, false),
        Field::new("relhastriggers", DataType::Boolean, false),
        Field::new("reloftype", DataType::Int32, false),
        Field::new("relacl", DataType::Utf8, true),
        Field::new("relfrozenxid", DataType::Int32, false),
        Field::new("relrowsecurity", DataType::Boolean, false),
        Field::new("relforcerowsecurity", DataType::Boolean, false),
        Field::new("relminmxid", DataType::Int32, false),
        // MEDULLA-DURABLE-KERNEL-R035.2: `reloptions` is a pg `text[]` the dump
        // client reads with `array_remove(...)` and `= ANY (c.reloptions)`; an
        // engine table carries no storage options, so every row answers the empty
        // list — shaped like the real column, never a scalar the array operators
        // cannot plan against.
        Field::new(
            "reloptions",
            DataType::List(Arc::new(Field::new("item", DataType::Utf8, true))),
            true,
        ),
        Field::new("relispartition", DataType::Boolean, false),
        Field::new("reltoastrelid", DataType::Int32, false),
        Field::new("relfilenode", DataType::Int32, false),
        // MEDULLA-DURABLE-KERNEL-R035.2: the columns a `pg_dump` client of
        // PostgreSQL 17 or 18 reads from `pg_class`. The engine keeps none of
        // these facts either: no relation is a populated materialized view,
        // no relation carries a replica identity beyond the default, no
        // relation is all-frozen, and no relation page is all-visible.
        Field::new("relallvisible", DataType::Int32, false),
        Field::new("relispopulated", DataType::Boolean, false),
        Field::new("relreplident", DataType::Utf8, false),
        Field::new("relallfrozen", DataType::Int32, false),
    ]));
    let n = rels.len();
    let oids: Vec<i32> = rels.iter().map(|r| r.oid).collect();
    let names: Vec<String> = rels.iter().map(|r| r.name.clone()).collect();
    let kinds: Vec<&str> = rels.iter().map(|r| r.kind.relkind()).collect();
    let natts: Vec<i32> = rels.iter().map(|r| r.columns.len() as i32).collect();
    let null_acls: Vec<Option<&str>> = vec![None; n];
    let mut options_builder = arrow::array::ListBuilder::new(arrow::array::StringBuilder::new());
    for _ in 0..n {
        options_builder.append(true);
    }
    let empty_options = options_builder.finish();
    // Two columns of the batch read the same `oids`: clone at the first (move)
    // use so the trailing column can clone it too.
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(oids.clone())),
            Arc::new(StringArray::from(names)),
            Arc::new(Int32Array::from(vec![PUBLIC_NAMESPACE_OID; n])),
            Arc::new(StringArray::from(kinds)),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Float64Array::from(vec![0.0; n])),
            Arc::new(Int32Array::from(natts)),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(StringArray::from(vec!["p"; n])),
            Arc::new(Int32Array::from(vec![10; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(vec![PG_CLASS_REL_OID; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(StringArray::from(null_acls)),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(empty_options),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(oids.clone())),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(StringArray::from(vec!["d"; n])),
            Arc::new(Int32Array::from(vec![0; n])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_class batch: {e}"))
}

/// `pg_attribute`: one row per (relation, column). `attnum` is 1-based; `atttypid` is
/// the reported pg type OID so a reflecting driver resolves each column's type.
/// MEDULLA-DURABLE-KERNEL-R035.2: the columns `pg_dump` reads when it reflects a
/// table's columns. The engine keeps none of these facts, so each answers the value
/// a plain owned column carries: no ACL, no collation, no statistics target, no
/// options; `attlen`/`attalign` report the reported type's pg width.
fn pg_attribute_batch(rels: &[CatalogRelation]) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("attrelid", DataType::Int32, false),
        Field::new("attname", DataType::Utf8, false),
        Field::new("atttypid", DataType::Int32, false),
        Field::new("attnum", DataType::Int32, false),
        Field::new("attnotnull", DataType::Boolean, false),
        Field::new("atttypmod", DataType::Int32, false),
        Field::new("attisdropped", DataType::Boolean, false),
        Field::new("attndims", DataType::Int32, false),
        Field::new("atthasdef", DataType::Boolean, false),
        Field::new("attacl", DataType::Utf8, true),
        Field::new("attlen", DataType::Int32, false),
        Field::new("attalign", DataType::Utf8, false),
        Field::new("attcollation", DataType::Int32, false),
        Field::new("attstattarget", DataType::Int32, false),
        Field::new("attoptions", DataType::Utf8, true),
    ]));
    let mut relids = Vec::new();
    let mut names = Vec::new();
    let mut typids = Vec::new();
    let mut nums = Vec::new();
    for r in rels {
        for c in &r.columns {
            relids.push(r.oid);
            names.push(c.name.clone());
            typids.push(c.type_oid);
            nums.push(c.ordinal);
        }
    }
    let total = names.len();
    let lens: Vec<i32> = typids.iter().map(|o| pg_type_len(*o)).collect();
    let aligns: Vec<&str> = typids.iter().map(|o| pg_type_align(*o)).collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(relids)),
            Arc::new(StringArray::from(names)),
            Arc::new(Int32Array::from(typids)),
            Arc::new(Int32Array::from(nums)),
            Arc::new(BooleanArray::from(vec![false; total])),
            Arc::new(Int32Array::from(vec![-1; total])),
            Arc::new(BooleanArray::from(vec![false; total])),
            Arc::new(Int32Array::from(vec![0; total])),
            Arc::new(BooleanArray::from(vec![false; total])),
            Arc::new(StringArray::from(vec![None::<&str>; total])),
            Arc::new(Int32Array::from(lens)),
            Arc::new(StringArray::from(aligns)),
            Arc::new(Int32Array::from(vec![0; total])),
            Arc::new(Int32Array::from(vec![-1; total])),
            Arc::new(StringArray::from(vec![None::<&str>; total])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_attribute batch: {e}"))
}

/// The pg `attlen` of a reported type OID: the fixed width for the fixed-width types,
/// -1 (varlena) for everything the coarse mapping collapses to `text`.
fn pg_type_len(oid: i32) -> i32 {
    match oid {
        OID_BOOL => 1,
        21 => 2,
        23 | 700 => 4,
        OID_INT8 | OID_FLOAT8 | 1114 => 8,
        _ => -1,
    }
}

/// The pg `attalign` of a reported type OID (char/span/int/double), the alignment the
/// real catalog reports for the same OID.
fn pg_type_align(oid: i32) -> &'static str {
    match oid {
        OID_BOOL => "c",
        21 => "s",
        23 | 700 | OID_TEXT | 1043 | 1114 | 17 | 19 | 1021 => "i",
        OID_INT8 | OID_FLOAT8 => "d",
        _ => "i",
    }
}

/// `pg_type`: the common set of pg types (bool/int2/int4/int8/float4/float8/text/
/// varchar/timestamp/bytea/name/oid/_float4). A reflecting driver looks up a column's
/// `atttypid` here to name its type; the four the engine emits are always present.
/// MEDULLA-DURABLE-KERNEL-R035.2: the columns a dump client reads when it reflects a
/// type. The engine serves no type I/O functions, so the function-name columns answer
/// NULL; the width/alignment/category columns answer the values the real catalog
/// reports for the same OID.
fn pg_type_batch() -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("oid", DataType::Int32, false),
        Field::new("typname", DataType::Utf8, false),
        Field::new("typnamespace", DataType::Int32, false),
        Field::new("typtype", DataType::Utf8, false),
        Field::new("typelem", DataType::Int32, false),
        Field::new("typlen", DataType::Int32, false),
        Field::new("typrelid", DataType::Int32, false),
        Field::new("typarray", DataType::Int32, false),
        Field::new("typbasetype", DataType::Int32, false),
        Field::new("typtypmod", DataType::Int32, false),
        Field::new("typnotnull", DataType::Boolean, false),
        Field::new("typdefaultbin", DataType::Utf8, true),
        Field::new("typdefault", DataType::Utf8, true),
        Field::new("typcollation", DataType::Int32, false),
        Field::new("typbyval", DataType::Boolean, false),
        Field::new("typalign", DataType::Utf8, false),
        Field::new("typstorage", DataType::Utf8, false),
        Field::new("typcategory", DataType::Utf8, false),
        Field::new("typispreferred", DataType::Boolean, false),
        Field::new("typdelim", DataType::Utf8, true),
        Field::new("typinput", DataType::Utf8, true),
        Field::new("typoutput", DataType::Utf8, true),
        Field::new("typreceive", DataType::Utf8, true),
        Field::new("typsend", DataType::Utf8, true),
        Field::new("typanalyze", DataType::Utf8, true),
        Field::new("typmodin", DataType::Utf8, true),
        Field::new("typmodout", DataType::Utf8, true),
        Field::new("typsubscript", DataType::Utf8, true),
        // The dump client's type TOC names the ACL, the owner and the definedness
        // beside the columns above (MEDULLA-DURABLE-KERNEL-R035.2).
        Field::new("typacl", DataType::Utf8, true),
        Field::new("typowner", DataType::Int32, false),
        Field::new("typisdefined", DataType::Boolean, false),
    ]));
    let oids: Vec<i32> = vec![
        OID_BOOL, 21, 23, OID_INT8, 26, 700, OID_FLOAT8, OID_TEXT, 1043, 1114, 17, 19, 1021,
    ];
    let names: Vec<&str> = oids.iter().map(|o| pg_typname(*o)).collect();
    // typlen: fixed for scalar bool/ints/floats, -1 (varlena) for text/varchar/bytea/array.
    let lens: Vec<i32> = oids
        .iter()
        .map(|o| match *o {
            OID_BOOL => 1,
            21 => 2,
            23 | 26 | 700 => 4,
            OID_INT8 | OID_FLOAT8 | 1114 => 8,
            _ => -1,
        })
        .collect();
    let byval: Vec<bool> = oids
        .iter()
        .map(|o| matches!(*o, OID_BOOL | 21 | 23 | 26 | 700))
        .collect();
    let aligns: Vec<&str> = oids.iter().map(|o| pg_type_align(*o)).collect();
    let categories: Vec<&str> = oids
        .iter()
        .map(|o| match *o {
            OID_BOOL => "B",
            OID_TEXT | 1043 => "S",
            1114 => "D",
            17 | 19 | 1021 => "U",
            _ => "N",
        })
        .collect();
    let array_oids: Vec<i32> = oids
        .iter()
        .map(|o| match *o {
            OID_BOOL => 1000,
            17 => 1001,
            19 => 1003,
            21 => 1005,
            23 => 1007,
            OID_TEXT => 1009,
            1043 => 1015,
            OID_INT8 => 1016,
            26 => 1028,
            1021 => 1021,
            OID_FLOAT8 => 1022,
            1114 => 1115,
            _ => 0,
        })
        .collect();
    let n = oids.len();
    let nulls = vec![None::<&str>; n];
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(oids)),
            Arc::new(StringArray::from(names)),
            Arc::new(Int32Array::from(vec![PG_CATALOG_NAMESPACE_OID; n])),
            Arc::new(StringArray::from(vec!["b"; n])), // base type
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(lens)),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(array_oids)),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(Int32Array::from(vec![-1; n])),
            Arc::new(BooleanArray::from(vec![false; n])),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(Int32Array::from(vec![0; n])),
            Arc::new(BooleanArray::from(byval)),
            Arc::new(StringArray::from(aligns)),
            Arc::new(StringArray::from(vec!["p"; n])),
            Arc::new(StringArray::from(categories)),
            Arc::new(BooleanArray::from(vec![false; n])),
            // typdelim: every built-in type delimits array elements with a comma.
            Arc::new(StringArray::from(vec![Some(","); n])),
            // typinput .. typsubscript: the engine names no I/O or subscript routine.
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            Arc::new(StringArray::from(nulls.clone())),
            // typacl: no explicit ACL, the same NULL `acldefault` answers.
            Arc::new(StringArray::from(nulls.clone())),
            // typowner: the bootstrap superuser owns the engine's built-in types.
            Arc::new(Int32Array::from(vec![PROC_OWNER_BOOTSTRAP; n])),
            // typisdefined: every type the catalog names is defined.
            Arc::new(BooleanArray::from(vec![true; n])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_type batch: {e}"))
}

/// `pg_proc`: one row per durable SQL stored function (CONCEPT:MEDULLA-KG.query.create-drop-function). `prokind='f'`;
/// `prorettype` maps the declared scalar return type (a table/setof function reports
/// `record`-ish `text`); `prosrc` is the stored body.
fn pg_proc_batch(functions: &[StoredFunction]) -> Result<(SchemaRef, RecordBatch), String> {
    use medulla_tables::schema::FunctionReturns;
    let schema = Arc::new(Schema::new(vec![
        Field::new("oid", DataType::Int32, false),
        Field::new("proname", DataType::Utf8, false),
        Field::new("pronamespace", DataType::Int32, false),
        Field::new("prorettype", DataType::Int32, false),
        Field::new("pronargs", DataType::Int32, false),
        Field::new("prokind", DataType::Utf8, false),
        Field::new("proretset", DataType::Boolean, false),
        Field::new("prosrc", DataType::Utf8, false),
        // MEDULLA-DURABLE-KERNEL-R035.2: the columns a dump client's function
        // TOC queries name beside the ones above (`getProcedures`/`getAggregates`
        // read prolang, proargtypes, proacl and proowner next to proname and
        // prorettype). The engine answers them for its own stored functions: no
        // PostgreSQL language, the argument type OIDs as an oidvector's text, no
        // explicit ACL (the same NULL `acldefault` answers), the bootstrap
        // superuser as owner.
        Field::new("prolang", DataType::Int32, false),
        Field::new("proargtypes", DataType::Utf8, false),
        Field::new("proacl", DataType::Utf8, true),
        Field::new("proowner", DataType::Int32, false),
    ]));
    let mut oids = Vec::new();
    let mut names = Vec::new();
    let mut rettypes = Vec::new();
    let mut nargs = Vec::new();
    let mut retset = Vec::new();
    let mut src = Vec::new();
    let mut langs = Vec::new();
    let mut argtypes = Vec::new();
    let mut acls: Vec<Option<&str>> = Vec::new();
    let mut owners = Vec::new();
    for (i, f) in functions.iter().enumerate() {
        oids.push(PROC_OID_BASE + i as i32);
        names.push(f.name.clone());
        let rettype = match &f.returns {
            FunctionReturns::Scalar(t) => sql_type_name_to_oid(t),
            // A set/table function's row type isn't a scalar pg type; report `text`.
            FunctionReturns::Table(_) | FunctionReturns::SetOf(_) => OID_TEXT,
        };
        rettypes.push(rettype);
        nargs.push(f.args.len() as i32);
        retset.push(f.is_table());
        src.push(f.body.clone());
        langs.push(PROC_LANG_NONE);
        let arg_oids = f
            .args
            .iter()
            .map(|a| sql_type_name_to_oid(&a.type_name).to_string())
            .collect::<Vec<_>>()
            .join(",");
        argtypes.push(format!("{{{arg_oids}}}"));
        acls.push(None);
        owners.push(PROC_OWNER_BOOTSTRAP);
    }
    let n = functions.len();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(oids)),
            Arc::new(StringArray::from(names)),
            Arc::new(Int32Array::from(vec![PUBLIC_NAMESPACE_OID; n])),
            Arc::new(Int32Array::from(rettypes)),
            Arc::new(Int32Array::from(nargs)),
            Arc::new(StringArray::from(vec!["f"; n])),
            Arc::new(BooleanArray::from(retset)),
            Arc::new(StringArray::from(src)),
            Arc::new(Int32Array::from(langs)),
            Arc::new(StringArray::from(argtypes)),
            Arc::new(StringArray::from(acls)),
            Arc::new(Int32Array::from(owners)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_proc batch: {e}"))
}

/// `pg_database`: the single synthetic database row (`medulla`).
fn pg_database_batch() -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("oid", DataType::Int32, false),
        Field::new("datname", DataType::Utf8, false),
        Field::new("datdba", DataType::Int32, false),
        Field::new("encoding", DataType::Int32, false),
        Field::new("datcollate", DataType::Utf8, false),
        Field::new("datctype", DataType::Utf8, false),
        Field::new("datistemplate", DataType::Boolean, false),
        Field::new("datallowconn", DataType::Boolean, false),
        // MEDULLA-DURABLE-KERNEL-R035.2: the columns `pg_dump` reads when it reflects
        // the database it is connected to. The engine keeps no frozen-xid history, no
        // database ACL, no connection limit and no per-database tablespace.
        Field::new("datfrozenxid", DataType::Int32, false),
        Field::new("datacl", DataType::Utf8, true),
        Field::new("datconnlimit", DataType::Int32, false),
        Field::new("dattablespace", DataType::Int32, false),
    ]));
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int32Array::from(vec![DATABASE_OID])),
            Arc::new(StringArray::from(vec!["medulla"])),
            Arc::new(Int32Array::from(vec![10])),
            Arc::new(Int32Array::from(vec![6])), // 6 = UTF8
            Arc::new(StringArray::from(vec!["en_US.UTF-8"])),
            Arc::new(StringArray::from(vec!["en_US.UTF-8"])),
            Arc::new(BooleanArray::from(vec![false])),
            Arc::new(BooleanArray::from(vec![true])),
            Arc::new(Int32Array::from(vec![0])),
            Arc::new(StringArray::from(vec![None::<&str>])),
            Arc::new(Int32Array::from(vec![-1])),
            Arc::new(Int32Array::from(vec![0])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_database batch: {e}"))
}

/// `pg_settings`: a minimal set of GUCs a client may probe (`name`/`setting` plus a few
/// descriptive columns). Not exhaustive — the values a `psql`/ORM connect commonly reads.
fn pg_settings_batch() -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("name", DataType::Utf8, false),
        Field::new("setting", DataType::Utf8, false),
        Field::new("unit", DataType::Utf8, true),
        Field::new("category", DataType::Utf8, false),
        Field::new("short_desc", DataType::Utf8, false),
        Field::new("vartype", DataType::Utf8, false),
        Field::new("source", DataType::Utf8, false),
    ]));
    let rows: &[(&str, &str, &str)] = &[
        ("server_version", "16.6", "string"),
        ("server_encoding", "UTF8", "string"),
        ("client_encoding", "UTF8", "string"),
        ("DateStyle", "ISO, MDY", "string"),
        ("TimeZone", "UTC", "string"),
        ("standard_conforming_strings", "on", "bool"),
        ("integer_datetimes", "on", "bool"),
        ("max_connections", "100", "integer"),
    ];
    let names: Vec<&str> = rows.iter().map(|r| r.0).collect();
    let settings: Vec<&str> = rows.iter().map(|r| r.1).collect();
    let vartypes: Vec<&str> = rows.iter().map(|r| r.2).collect();
    let n = rows.len();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(settings)),
            Arc::new(StringArray::from(vec![None::<&str>; n])),
            Arc::new(StringArray::from(vec!["medulla"; n])),
            Arc::new(StringArray::from(vec![""; n])),
            Arc::new(StringArray::from(vartypes)),
            Arc::new(StringArray::from(vec!["default"; n])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_settings batch: {e}"))
}

// ── information_schema tables ─────────────────────────────────────────────────

/// `information_schema.schemata`: one row per schema.
fn info_schemata_batch() -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("catalog_name", DataType::Utf8, false),
        Field::new("schema_name", DataType::Utf8, false),
        Field::new("schema_owner", DataType::Utf8, false),
    ]));
    let n = 3;
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec!["medulla"; n])),
            Arc::new(StringArray::from(vec![
                "public",
                "pg_catalog",
                "information_schema",
            ])),
            Arc::new(StringArray::from(vec!["epistemic"; n])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.schemata batch: {e}"))
}

/// `information_schema.tables`: one row per relation, `table_type` = `BASE TABLE`/`VIEW`.
fn info_tables_batch(rels: &[CatalogRelation]) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("table_catalog", DataType::Utf8, false),
        Field::new("table_schema", DataType::Utf8, false),
        Field::new("table_name", DataType::Utf8, false),
        Field::new("table_type", DataType::Utf8, false),
    ]));
    let n = rels.len();
    let names: Vec<String> = rels.iter().map(|r| r.name.clone()).collect();
    let types: Vec<&str> = rels.iter().map(|r| r.kind.table_type()).collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec!["medulla"; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(types)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.tables batch: {e}"))
}

/// `information_schema.columns`: one row per (relation, column), with the SQL-standard
/// `data_type`/`udt_name` and `ordinal_position` a reflecting ORM reads.
fn info_columns_batch(rels: &[CatalogRelation]) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("table_catalog", DataType::Utf8, false),
        Field::new("table_schema", DataType::Utf8, false),
        Field::new("table_name", DataType::Utf8, false),
        Field::new("column_name", DataType::Utf8, false),
        Field::new("ordinal_position", DataType::Int32, false),
        Field::new("is_nullable", DataType::Utf8, false),
        Field::new("data_type", DataType::Utf8, false),
        Field::new("udt_name", DataType::Utf8, false),
    ]));
    let mut tnames = Vec::new();
    let mut cnames = Vec::new();
    let mut ords = Vec::new();
    let mut dtypes = Vec::new();
    let mut udts = Vec::new();
    for r in rels {
        for c in &r.columns {
            tnames.push(r.name.clone());
            cnames.push(c.name.clone());
            ords.push(c.ordinal);
            let (dt, udt) = oid_to_sql_type(c.type_oid);
            dtypes.push(dt);
            udts.push(udt);
        }
    }
    let n = cnames.len();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec!["medulla"; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(tnames)),
            Arc::new(StringArray::from(cnames)),
            Arc::new(Int32Array::from(ords)),
            // Nullability isn't tracked structurally in the schema-on-read projection;
            // report `YES` (a plausible, non-failing default). CONCEPT:MEDULLA-KG.query.route-create-view-create.
            Arc::new(StringArray::from(vec!["YES"; n])),
            Arc::new(StringArray::from(dtypes)),
            Arc::new(StringArray::from(udts)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.columns batch: {e}"))
}

/// `information_schema.views`: one row per durable view, with its stored SELECT text.
fn info_views_batch(views: &[(String, String)]) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("table_catalog", DataType::Utf8, false),
        Field::new("table_schema", DataType::Utf8, false),
        Field::new("table_name", DataType::Utf8, false),
        Field::new("view_definition", DataType::Utf8, false),
        Field::new("check_option", DataType::Utf8, false),
        Field::new("is_updatable", DataType::Utf8, false),
    ]));
    let n = views.len();
    let names: Vec<String> = views.iter().map(|(nm, _)| nm.clone()).collect();
    let defs: Vec<String> = views.iter().map(|(_, sel)| sel.clone()).collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec!["medulla"; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(defs)),
            Arc::new(StringArray::from(vec!["NONE"; n])),
            Arc::new(StringArray::from(vec!["NO"; n])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.views batch: {e}"))
}

/// `pg_views`: one row per durable view, the catalog relation the federation
/// introspection reads view definitions through (MEDULLA-DURABLE-KERNEL-R035.2).
/// A view in Postgres, so it carries no `tableoid`; `viewowner` answers the
/// resolved name, `postgres`, the bootstrap superuser the engine's durable
/// views belong to.
fn pg_views_batch(views: &[(String, String)]) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("schemaname", DataType::Utf8, false),
        Field::new("viewname", DataType::Utf8, false),
        Field::new("viewowner", DataType::Utf8, false),
        Field::new("definition", DataType::Utf8, false),
    ]));
    let n = views.len();
    let names: Vec<String> = views.iter().map(|(nm, _)| nm.clone()).collect();
    let defs: Vec<String> = views.iter().map(|(_, sel)| sel.clone()).collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(vec!["postgres"; n])),
            Arc::new(StringArray::from(defs)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("pg_views batch: {e}"))
}

/// `information_schema.routines`: one row per durable SQL stored function (CONCEPT:MEDULLA-KG.query.create-drop-function).
fn info_routines_batch(functions: &[StoredFunction]) -> Result<(SchemaRef, RecordBatch), String> {
    use medulla_tables::schema::FunctionReturns;
    let schema = Arc::new(Schema::new(vec![
        Field::new("routine_catalog", DataType::Utf8, false),
        Field::new("routine_schema", DataType::Utf8, false),
        Field::new("routine_name", DataType::Utf8, false),
        Field::new("routine_type", DataType::Utf8, false),
        Field::new("data_type", DataType::Utf8, false),
        Field::new("routine_definition", DataType::Utf8, false),
        Field::new("external_language", DataType::Utf8, false),
    ]));
    let n = functions.len();
    let names: Vec<String> = functions.iter().map(|f| f.name.clone()).collect();
    let dtypes: Vec<&str> = functions
        .iter()
        .map(|f| match &f.returns {
            FunctionReturns::Scalar(t) => oid_to_sql_type(sql_type_name_to_oid(t)).0,
            FunctionReturns::Table(_) | FunctionReturns::SetOf(_) => "record",
        })
        .collect();
    let defs: Vec<String> = functions.iter().map(|f| f.body.clone()).collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(vec!["medulla"; n])),
            Arc::new(StringArray::from(vec!["public"; n])),
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(vec!["FUNCTION"; n])),
            Arc::new(StringArray::from(dtypes)),
            Arc::new(StringArray::from(defs)),
            Arc::new(StringArray::from(vec!["SQL"; n])),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.routines batch: {e}"))
}

/// `information_schema.property_graphs`: one row per admitted property graph.
///
/// This is the EG-local SQL/PGQ subset. A missing three-part catalog is emitted
/// as an empty string; an unqualified property-graph name has already resolved
/// to the `public` schema in its admitted catalog record.
fn info_property_graphs_batch(
    records: &[PropertyGraphCatalogRecord],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("property_graph_catalog", DataType::Utf8, false),
        Field::new("property_graph_schema", DataType::Utf8, false),
        Field::new("property_graph_name", DataType::Utf8, false),
    ]));
    let catalogs: Vec<String> = records
        .iter()
        .map(|record| {
            record
                .name
                .catalog
                .as_ref()
                .map(|catalog| catalog.value().to_string())
                .unwrap_or_default()
        })
        .collect();
    let schemas: Vec<String> = records
        .iter()
        .map(|record| record.name.schema.value().to_string())
        .collect();
    let names: Vec<String> = records
        .iter()
        .map(|record| record.name.object.value().to_string())
        .collect();
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(catalogs)),
            Arc::new(StringArray::from(schemas)),
            Arc::new(StringArray::from(names)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.property_graphs batch: {e}"))
}

/// Resolve an admitted relation name into its catalog/schema/object columns.
/// Admission canonicalizes unqualified element relations to `public`, but the
/// explicit defaults here keep the projection total for records from any
/// valid catalog revision.
fn relation_catalog_parts(name: &SqlName) -> (String, String, String) {
    match name.0.as_slice() {
        [object] => (
            String::new(),
            "public".to_string(),
            object.value().to_string(),
        ),
        [schema, object] => (
            String::new(),
            schema.value().to_string(),
            object.value().to_string(),
        ),
        [catalog, schema, object] => (
            catalog.value().to_string(),
            schema.value().to_string(),
            object.value().to_string(),
        ),
        _ => unreachable!("validated SQL relation name has one to three parts"),
    }
}

/// `information_schema.pg_element_tables`: one row for each admitted vertex or
/// edge element table in each property graph.
fn info_pg_element_tables_batch(
    records: &[PropertyGraphCatalogRecord],
) -> Result<(SchemaRef, RecordBatch), String> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("property_graph_catalog", DataType::Utf8, false),
        Field::new("property_graph_schema", DataType::Utf8, false),
        Field::new("property_graph_name", DataType::Utf8, false),
        Field::new("element_table_catalog", DataType::Utf8, false),
        Field::new("element_table_schema", DataType::Utf8, false),
        Field::new("element_table_name", DataType::Utf8, false),
        Field::new("element_table_kind", DataType::Utf8, false),
    ]));
    let mut graph_catalogs = Vec::new();
    let mut graph_schemas = Vec::new();
    let mut graph_names = Vec::new();
    let mut table_catalogs = Vec::new();
    let mut table_schemas = Vec::new();
    let mut table_names = Vec::new();
    let mut table_kinds = Vec::new();

    for record in records {
        let graph_catalog = record
            .name
            .catalog
            .as_ref()
            .map(|catalog| catalog.value().to_string())
            .unwrap_or_default();
        let graph_schema = record.name.schema.value().to_string();
        let graph_name = record.name.object.value().to_string();
        for (kind, relation) in record
            .accepted_definition
            .vertex_tables
            .iter()
            .map(|table| ("VERTEX", &table.relation))
            .chain(
                record
                    .accepted_definition
                    .edge_tables
                    .iter()
                    .map(|table| ("EDGE", &table.relation)),
            )
        {
            let (table_catalog, table_schema, table_name) = relation_catalog_parts(relation);
            graph_catalogs.push(graph_catalog.clone());
            graph_schemas.push(graph_schema.clone());
            graph_names.push(graph_name.clone());
            table_catalogs.push(table_catalog);
            table_schemas.push(table_schema);
            table_names.push(table_name);
            table_kinds.push(kind);
        }
    }
    RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(StringArray::from(graph_catalogs)),
            Arc::new(StringArray::from(graph_schemas)),
            Arc::new(StringArray::from(graph_names)),
            Arc::new(StringArray::from(table_catalogs)),
            Arc::new(StringArray::from(table_schemas)),
            Arc::new(StringArray::from(table_names)),
            Arc::new(StringArray::from(table_kinds)),
        ],
    )
    .map(|b| (schema, b))
    .map_err(|e| format!("information_schema.pg_element_tables batch: {e}"))
}

// ── catalog scalar functions ──────────────────────────────────────────────────

/// A zero-argument constant-string scalar function (`version()` / `current_schema()` /
/// `current_database()` / `current_user`). Implemented as a `ScalarUDFImpl` so
/// DataFusion's zero-arity call path returns the fixed value.
#[derive(Debug, PartialEq, Eq, Hash)]
struct ConstStringUdf {
    name: String,
    value: String,
    signature: Signature,
}

impl ConstStringUdf {
    pub fn new(name: &str, value: &str) -> Self {
        Self {
            name: name.to_string(),
            value: value.to_string(),
            signature: Signature::exact(vec![], Volatility::Stable),
        }
    }
}

impl ScalarUDFImpl for ConstStringUdf {
    fn name(&self) -> &str {
        &self.name
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Utf8)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        let rows = call.number_rows;
        let arr: ArrayRef = Arc::new(StringArray::from(vec![self.value.clone(); rows]));
        Ok(ColumnarValue::Array(arr))
    }
}

/// Build a constant-string catalog function as a registrable [`ScalarUDF`].
fn const_string_udf(name: &str, value: &str) -> ScalarUDF {
    ScalarUDF::from(ConstStringUdf::new(name, value))
}

/// A variadic catalog helper that returns a constant TEXT value (empty string or NULL)
/// regardless of its arguments — for `pg_get_expr`/`pg_get_userbyid`/`obj_description`
/// and friends, whose full fidelity (real defaults/ACLs/comments) the engine does not
/// model. Accepts any arg count/types so a 1- or 2-arg reflect call resolves (CONCEPT:MEDULLA-KG.query.route-create-view-create).
#[derive(Debug, PartialEq, Eq, Hash)]
struct ConstTextUdf {
    name: String,
    /// `Some(s)` → return that string; `None` → return SQL NULL.
    value: Option<String>,
    signature: Signature,
}

impl ConstTextUdf {
    pub fn new(name: &str, value: Option<&str>) -> Self {
        Self {
            name: name.to_string(),
            value: value.map(|s| s.to_string()),
            // Accept any args (1..n) OR zero args, so every reflect-call arity resolves.
            signature: Signature::one_of(
                vec![TypeSignature::VariadicAny, TypeSignature::Nullary],
                Volatility::Stable,
            ),
        }
    }
}

impl ScalarUDFImpl for ConstTextUdf {
    fn name(&self) -> &str {
        &self.name
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Utf8)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        // One value per row of the batch, and none for a batch with no rows.
        let n = call.number_rows;
        let arr: ArrayRef = Arc::new(StringArray::from(vec![self.value.clone(); n]));
        Ok(ColumnarValue::Array(arr))
    }
}

/// `pg_catalog.pg_table_is_visible(oid) -> bool` (CONCEPT:MEDULLA-KG.query.route-create-view-create). psql's `\d` filters
/// relations by search-path visibility; the engine has a single visible `public` schema,
/// so every relation is visible → always `true`. Variadic-any so any oid arg type binds.
#[derive(Debug, PartialEq, Eq, Hash)]
struct PgTableIsVisibleUdf {
    signature: Signature,
}

impl Default for PgTableIsVisibleUdf {
    fn default() -> Self {
        Self {
            signature: Signature::one_of(
                vec![TypeSignature::VariadicAny, TypeSignature::Nullary],
                Volatility::Stable,
            ),
        }
    }
}

impl ScalarUDFImpl for PgTableIsVisibleUdf {
    fn name(&self) -> &str {
        "pg_table_is_visible"
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Boolean)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        // One value per row of the batch, and none for a batch with no rows.
        let n = call.number_rows;
        let arr: ArrayRef = Arc::new(BooleanArray::from(vec![true; n]));
        Ok(ColumnarValue::Array(arr))
    }
}

/// `format_type(oid, typmod) -> text` (CONCEPT:MEDULLA-KG.query.route-create-view-create). Maps the type OID in the FIRST
/// argument to its pg type name (ignoring `typmod`, whose length/precision detail the
/// engine's coarse types don't carry). Variadic so a 1- or 2-arg call resolves.
#[derive(Debug, PartialEq, Eq, Hash)]
struct FormatTypeUdf {
    signature: Signature,
}

impl Default for FormatTypeUdf {
    fn default() -> Self {
        Self {
            signature: Signature::variadic_any(Volatility::Stable),
        }
    }
}

impl ScalarUDFImpl for FormatTypeUdf {
    fn name(&self) -> &str {
        "format_type"
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Utf8)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        let args = &call.args;
        // One value per row of the batch, and none for a batch with no rows.
        let n = call.number_rows;
        use arrow::compute::cast;
        let arrays = ColumnarValue::values_to_arrays(args)?;
        // First arg is the type OID; cast to Int32 so any integer/typed oid input reads.
        let oid_col = arrays.first().and_then(|a| cast(a, &DataType::Int32).ok());
        let out: StringArray = (0..n)
            .map(|i| match &oid_col {
                Some(a) => {
                    let a = a.as_any().downcast_ref::<Int32Array>();
                    match a {
                        Some(a) if !a.is_null(i.min(a.len().saturating_sub(1))) => {
                            let idx = i.min(a.len().saturating_sub(1));
                            Some(pg_typname(a.value(idx)).to_string())
                        }
                        _ => Some("text".to_string()),
                    }
                }
                None => Some("text".to_string()),
            })
            .collect();
        Ok(ColumnarValue::Array(Arc::new(out) as ArrayRef))
    }
}

/// `pg_get_constraintdef(oid[, bool])` (MEDULLA-DURABLE-KERNEL-R035.2): the constraint
/// definition the dump client writes into the archive and `pg_restore` replays. The
/// text is the engine's own DDL spelling — `PRIMARY KEY (cols)`, `UNIQUE (cols)`,
/// `CHECK (pred)`, `FOREIGN KEY (cols) REFERENCES t (cols) [ON UPDATE …] [ON DELETE …]`
/// — so a replayed constraint is the constraint the engine enforces.
#[derive(Debug, PartialEq, Eq)]
struct PgGetConstraintdefUdf {
    signature: Signature,
    constraints: Vec<ConstraintRow>,
}

// `ScalarUDFImpl` requires `DynHash`. A `CHECK` predicate carries a
// `medulla_tables::schema::CheckExpr`, which is not `Hash`, so the row vector
// cannot contribute; the signature is hashed alone. Equal values (derived `Eq`
// over every field) always hash equal, which is the only direction the bound
// needs.
impl std::hash::Hash for PgGetConstraintdefUdf {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.signature.hash(state);
    }
}

impl PgGetConstraintdefUdf {
    fn new(constraints: Vec<ConstraintRow>) -> Self {
        Self {
            signature: Signature::variadic_any(Volatility::Stable),
            constraints,
        }
    }

    /// The definition text for a `pg_constraint.oid`; `None` when no constraint
    /// carries that OID.
    fn constraint_def(&self, oid: i32) -> Option<String> {
        let idx = oid.checked_sub(CONSTRAINT_OID_BASE)? as usize;
        constraint_def_sql(self.constraints.get(idx)?)
    }
}

impl ScalarUDFImpl for PgGetConstraintdefUdf {
    fn name(&self) -> &str {
        "pg_get_constraintdef"
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Utf8)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        let args = &call.args;
        // One value per row of the batch, and none for a batch with no rows.
        let n = call.number_rows;
        use arrow::compute::cast;
        let arrays = ColumnarValue::values_to_arrays(args)?;
        // First arg is the constraint OID; cast to Int32 so any integer input reads.
        let oid_col = arrays.first().and_then(|a| cast(a, &DataType::Int32).ok());
        let out: StringArray = (0..n)
            .map(|i| match &oid_col {
                Some(a) => {
                    let a = a.as_any().downcast_ref::<Int32Array>();
                    match a {
                        Some(a) if !a.is_null(i.min(a.len().saturating_sub(1))) => {
                            let idx = i.min(a.len().saturating_sub(1));
                            self.constraint_def(a.value(idx))
                        }
                        _ => None,
                    }
                }
                None => None,
            })
            .collect();
        Ok(ColumnarValue::Array(Arc::new(out) as ArrayRef))
    }
}

/// The `pg_get_constraintdef` text of one constraint.
fn constraint_def_sql(constraint: &ConstraintRow) -> Option<String> {
    let cols = constraint.columns.join(", ");
    match constraint.kind {
        ConstraintKind::PrimaryKey => Some(format!("PRIMARY KEY ({cols})")),
        ConstraintKind::Unique => Some(format!("UNIQUE ({cols})")),
        ConstraintKind::Check => match &constraint.check_expr {
            Some(expr) => Some(format!("CHECK ({})", check_expr_sql(expr))),
            // Unreachable today: every CHECK row carries its predicate. A placeholder
            // that does not parse fails a restore loudly instead of silently dropping
            // the constraint.
            None => Some("CHECK (...)".to_string()),
        },
        ConstraintKind::ForeignKey => {
            let mut def = match &constraint.target {
                Some(target) => format!(
                    "FOREIGN KEY ({cols}) REFERENCES {} ({})",
                    target.table,
                    target.columns.join(", ")
                ),
                None => format!("FOREIGN KEY ({cols})"),
            };
            if let Some(target) = &constraint.target {
                if target.on_update != "a" {
                    def.push_str(&format!(" ON UPDATE {}", ref_action_sql(target.on_update)));
                }
                if target.on_delete != "a" {
                    def.push_str(&format!(" ON DELETE {}", ref_action_sql(target.on_delete)));
                }
            }
            if constraint.deferrable {
                def.push_str(" DEFERRABLE");
                def.push_str(if constraint.initially_deferred {
                    " INITIALLY DEFERRED"
                } else {
                    " INITIALLY IMMEDIATE"
                });
            }
            Some(def)
        }
    }
}

/// A referential action's SQL spelling from its `pg_constraint.confupdtype` /
/// `confdeltype` code.
fn ref_action_sql(code: &str) -> &'static str {
    match code {
        "r" => "RESTRICT",
        "c" => "CASCADE",
        "n" => "SET NULL",
        _ => "NO ACTION",
    }
}

/// One index's `pg_get_indexdef` answer, precomputed at registration
/// (MEDULLA-DURABLE-KERNEL-R035.2).
#[derive(Debug, PartialEq, Eq, Hash)]
struct PgIndexDefRow {
    indexrelid: i32,
    name: String,
    table: String,
    unique: bool,
    /// `(column, descending)` in key order.
    columns: Vec<(String, bool)>,
}

/// `pg_get_indexdef(indexrelid)` (MEDULLA-DURABLE-KERNEL-R035.2): the index
/// definition the dump client writes into the archive and `pg_restore` replays. The
/// engine's btree indexes need no `USING` clause on replay, so the text names the
/// access method implicitly — `CREATE [UNIQUE] INDEX name ON table (col [DESC], …)`.
#[derive(Debug, PartialEq, Eq, Hash)]
struct PgGetIndexdefUdf {
    signature: Signature,
    indexes: Vec<PgIndexDefRow>,
}

impl PgGetIndexdefUdf {
    fn new(indexes: Vec<PgIndexDefRow>) -> Self {
        Self {
            signature: Signature::variadic_any(Volatility::Stable),
            indexes,
        }
    }

    fn index_def(&self, indexrelid: i32) -> Option<String> {
        let row = self.indexes.iter().find(|r| r.indexrelid == indexrelid)?;
        let unique = if row.unique { "UNIQUE " } else { "" };
        let cols: Vec<String> = row
            .columns
            .iter()
            .map(|(name, desc)| {
                if *desc {
                    format!("{name} DESC")
                } else {
                    name.clone()
                }
            })
            .collect();
        Some(format!(
            "CREATE {unique}INDEX {} ON {} ({})",
            row.name,
            row.table,
            cols.join(", ")
        ))
    }
}

impl ScalarUDFImpl for PgGetIndexdefUdf {
    fn name(&self) -> &str {
        "pg_get_indexdef"
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Utf8)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        let args = &call.args;
        // One value per row of the batch, and none for a batch with no rows.
        let n = call.number_rows;
        use arrow::compute::cast;
        let arrays = ColumnarValue::values_to_arrays(args)?;
        let oid_col = arrays.first().and_then(|a| cast(a, &DataType::Int32).ok());
        let out: StringArray = (0..n)
            .map(|i| match &oid_col {
                Some(a) => {
                    let a = a.as_any().downcast_ref::<Int32Array>();
                    match a {
                        Some(a) if !a.is_null(i.min(a.len().saturating_sub(1))) => {
                            let idx = i.min(a.len().saturating_sub(1));
                            self.index_def(a.value(idx))
                        }
                        _ => None,
                    }
                }
                None => None,
            })
            .collect();
        Ok(ColumnarValue::Array(Arc::new(out) as ArrayRef))
    }
}

/// Does an identifier need double quotes to replay as itself? A plain lowercase
/// name (`[a-z_][a-z0-9_]*`) does not; anything else does. The engine reserves no
/// words, so the shape of the name is the only rule.
fn ident_needs_quotes(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c == '_' => {}
        _ => return true,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `quote_ident(text)` (MEDULLA-DURABLE-KERNEL-R035.2): the identifier's SQL text —
/// bare when it is a plain lowercase name, else double-quoted with `""` escapes —
/// so a dump client writes replayable identifiers from the catalog's text columns.
#[derive(Debug, PartialEq, Eq, Hash)]
struct QuoteIdentUdf {
    signature: Signature,
}

impl Default for QuoteIdentUdf {
    fn default() -> Self {
        Self {
            signature: Signature::variadic_any(Volatility::Stable),
        }
    }
}

impl ScalarUDFImpl for QuoteIdentUdf {
    fn name(&self) -> &str {
        "quote_ident"
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Utf8)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        let args = &call.args;
        // One value per row of the batch, and none for a batch with no rows.
        let n = call.number_rows;
        use arrow::compute::cast;
        let arrays = ColumnarValue::values_to_arrays(args)?;
        let val_col = arrays.first().and_then(|a| cast(a, &DataType::Utf8).ok());
        let out: StringArray = (0..n)
            .map(|i| match &val_col {
                Some(a) => {
                    let a = a.as_any().downcast_ref::<StringArray>();
                    match a {
                        Some(a) if !a.is_null(i.min(a.len().saturating_sub(1))) => {
                            let idx = i.min(a.len().saturating_sub(1));
                            let name = a.value(idx);
                            if ident_needs_quotes(name) {
                                Some(format!("\"{}\"", name.replace('"', "\"\"")))
                            } else {
                                Some(name.to_string())
                            }
                        }
                        _ => None,
                    }
                }
                None => None,
            })
            .collect();
        Ok(ColumnarValue::Array(Arc::new(out) as ArrayRef))
    }
}

/// `quote_literal(text)` (MEDULLA-DURABLE-KERNEL-R035.2): the literal's SQL text —
/// single-quoted with `''` escapes — so a dump client writes replayable literals.
#[derive(Debug, PartialEq, Eq, Hash)]
struct QuoteLiteralUdf {
    signature: Signature,
}

impl Default for QuoteLiteralUdf {
    fn default() -> Self {
        Self {
            signature: Signature::variadic_any(Volatility::Stable),
        }
    }
}

impl ScalarUDFImpl for QuoteLiteralUdf {
    fn name(&self) -> &str {
        "quote_literal"
    }
    fn signature(&self) -> &Signature {
        &self.signature
    }
    fn return_type(&self, _arg_types: &[DataType]) -> DfResult<DataType> {
        Ok(DataType::Utf8)
    }
    fn invoke_with_args(
        &self,
        call: datafusion::logical_expr::ScalarFunctionArgs,
    ) -> DfResult<ColumnarValue> {
        let args = &call.args;
        // One value per row of the batch, and none for a batch with no rows.
        let n = call.number_rows;
        use arrow::compute::cast;
        let arrays = ColumnarValue::values_to_arrays(args)?;
        let val_col = arrays.first().and_then(|a| cast(a, &DataType::Utf8).ok());
        let out: StringArray = (0..n)
            .map(|i| match &val_col {
                Some(a) => {
                    let a = a.as_any().downcast_ref::<StringArray>();
                    match a {
                        Some(a) if !a.is_null(i.min(a.len().saturating_sub(1))) => {
                            let idx = i.min(a.len().saturating_sub(1));
                            Some(format!("'{}'", a.value(idx).replace('\'', "''")))
                        }
                        _ => None,
                    }
                }
                None => None,
            })
            .collect();
        Ok(ColumnarValue::Array(Arc::new(out) as ArrayRef))
    }
}

/// `pg_options_to_table(options)` (MEDULLA-DURABLE-KERNEL-R035.2): the option list
/// as `(option_name, option_value)` rows. The engine's catalog relations carry no
/// option lists — storage options, foreign-data-wrapper options and user-mapping
/// options are all empty — so the function answers the shaped, empty relation: a
/// dump client reflects the right shape and sees no options.
#[derive(Debug, PartialEq, Eq, Hash)]
struct PgOptionsToTableFunc;

impl TableFunctionImpl for PgOptionsToTableFunc {
    fn call_with_args(&self, _args: TableFunctionArgs<'_, '_>) -> DfResult<Arc<dyn TableProvider>> {
        let schema = Arc::new(Schema::new(vec![
            Field::new("option_name", DataType::Utf8, false),
            Field::new("option_value", DataType::Utf8, false),
        ]));
        let mem = MemTable::try_new(schema, vec![vec![]])?;
        Ok(Arc::new(mem))
    }
}

/// Every Postgres catalog relation carries the system column `tableoid` (`pg_dump` selects
/// `n.tableoid`, `c.tableoid`, ...). A dump client resolves catalog objects through their
/// `(tableoid, oid)` catalog id — it registers each object it reads with the `tableoid` the
/// rows carry, and its `findXByOid` lookups name the relation's own catalog id — so every
/// row of a catalog relation carries that relation's real catalog oid, not a zero stand-in
/// (MEDULLA-DURABLE-KERNEL-R035.2).
fn with_tableoid(
    table: (SchemaRef, RecordBatch),
    oid: i32,
) -> Result<(SchemaRef, RecordBatch), String> {
    let (schema, batch) = table;
    if schema.column_with_name("tableoid").is_some() {
        return Ok((schema, batch));
    }
    let mut fields: Vec<Field> = schema.fields().iter().map(|f| f.as_ref().clone()).collect();
    fields.push(Field::new("tableoid", DataType::Int32, false));
    let mut columns = batch.columns().to_vec();
    columns.push(Arc::new(Int32Array::from(vec![oid; batch.num_rows()])));
    let widened = Arc::new(Schema::new(fields));
    RecordBatch::try_new(widened.clone(), columns)
        .map(|b| (widened, b))
        .map_err(|e| e.to_string())
}

/// The columns of a populated catalog relation whose fact the engine does not hold, with the
/// value a plain owned object carries: no compression, identity, generated value or missing
/// value on a column, no expression or predicate on an index, no parent on a constraint, the
/// operating system's locale provider on the database. A dump client of any served version
/// selects them (MEDULLA-DURABLE-KERNEL-R035.2).
fn plain_object_columns(name: &str) -> Vec<(&'static str, ScalarValue)> {
    let text = |value: &str| ScalarValue::Utf8(Some(value.to_string()));
    let flag = |value: bool| ScalarValue::Boolean(Some(value));
    let null = ScalarValue::Utf8(None);
    match name {
        "pg_attribute" => vec![
            // The one storage strategy `pg_type.typstorage` reports for every type.
            ("attstorage", text("p")),
            ("attcompression", text("")),
            ("attidentity", text("")),
            ("attgenerated", text("")),
            ("attislocal", flag(true)),
            ("attinhcount", ScalarValue::Int32(Some(0))),
            ("atthasmissing", flag(false)),
            ("attmissingval", null.clone()),
            ("attfdwoptions", null),
        ],
        "pg_index" => vec![
            ("indnullsnotdistinct", flag(false)),
            ("indisexclusion", flag(false)),
            ("indimmediate", flag(true)),
            ("indislive", flag(true)),
            ("indisreplident", flag(false)),
            ("indexprs", null.clone()),
            ("indpred", null),
        ],
        "pg_constraint" => vec![
            ("conparentid", ScalarValue::Int32(Some(0))),
            ("coninhcount", ScalarValue::Int32(Some(0))),
            ("connoinherit", flag(false)),
        ],
        "pg_database" => vec![
            ("datminmxid", ScalarValue::Int32(Some(1))),
            ("datlocprovider", text("c")),
            ("daticulocale", null.clone()),
            ("daticurules", null.clone()),
            ("datcollversion", null),
        ],
        _ => Vec::new(),
    }
}

/// Append [`plain_object_columns`] to a populated catalog relation.
fn with_plain_object_columns(
    table: (SchemaRef, RecordBatch),
    name: &str,
) -> Result<(SchemaRef, RecordBatch), String> {
    let (schema, batch) = table;
    let mut fields: Vec<Field> = schema.fields().iter().map(|f| f.as_ref().clone()).collect();
    let mut columns = batch.columns().to_vec();
    for (column, value) in plain_object_columns(name) {
        fields.push(Field::new(column, value.data_type(), value.is_null()));
        columns.push(
            value
                .to_array_of_size(batch.num_rows())
                .map_err(|e| e.to_string())?,
        );
    }
    let widened = Arc::new(Schema::new(fields));
    RecordBatch::try_new(widened.clone(), columns)
        .map(|b| (widened, b))
        .map_err(|e| e.to_string())
}

/// The catalog oid a Postgres catalog relation carries as its rows' `tableoid` — the same
/// constant a dump client's `findXByOid` lookup names (REL_16_STABLE's catalog headers).
/// The relations the engine registers as views or sets rather than catalogs (`pg_roles`,
/// `pg_settings`, `pg_stat_activity`, `pg_stat_database`, `pg_locks`, `pg_user_mappings`)
/// carry no catalog oid any client resolves through, so they read 0.
fn catalog_relation_oid(name: &str) -> i32 {
    match name {
        "pg_aggregate" => 2600,
        "pg_am" => 2601,
        "pg_amop" => 2602,
        "pg_amproc" => 2603,
        "pg_attribute" => 1249,
        "pg_cast" => 2605,
        "pg_class" => 1259,
        "pg_collation" => 3456,
        "pg_constraint" => 2606,
        "pg_conversion" => 2607,
        "pg_database" => 1262,
        "pg_db_role_setting" => 2964,
        "pg_default_acl" => 826,
        "pg_depend" => 2608,
        "pg_description" => 2609,
        "pg_enum" => 3501,
        "pg_event_trigger" => 3466,
        "pg_extension" => 3079,
        "pg_foreign_data_wrapper" => 2328,
        "pg_foreign_server" => 1417,
        "pg_foreign_table" => 3118,
        "pg_index" => 2610,
        "pg_inherits" => 2611,
        "pg_init_privs" => 3394,
        "pg_language" => 2612,
        "pg_largeobject" => 2613,
        "pg_largeobject_metadata" => 2995,
        "pg_namespace" => 2615,
        "pg_opclass" => 2616,
        "pg_operator" => 2617,
        "pg_opfamily" => 2753,
        "pg_partitioned_table" => 3350,
        "pg_policy" => 3256,
        "pg_proc" => 1255,
        "pg_publication" => 6104,
        "pg_publication_namespace" => 6237,
        "pg_publication_rel" => 6106,
        "pg_range" => 3541,
        "pg_rewrite" => 2618,
        "pg_seclabels" => 3596,
        "pg_sequence" => 2224,
        "pg_shseclabel" => 3592,
        "pg_statistic_ext" => 3381,
        "pg_subscription" => 6100,
        "pg_tablespace" => 1213,
        "pg_transform" => 3576,
        "pg_trigger" => 2620,
        "pg_ts_config" => 3602,
        "pg_ts_config_map" => 3603,
        "pg_ts_dict" => 3600,
        "pg_ts_parser" => 3601,
        "pg_ts_template" => 3764,
        "pg_type" => 1247,
        _ => 0,
    }
}

/// Register a `pg_catalog` relation: a catalog table, so it carries the `tableoid` system
/// column `pg_dump` selects. `information_schema` and `medulla_catalog` relations are views
/// in Postgres and carry no system column, so they register through
/// [`register_syscat_table`] unwidened.
fn register_pg_catalog_table(
    provider: &Arc<MemorySchemaProvider>,
    name: &str,
    table: (SchemaRef, RecordBatch),
) -> Result<(), String> {
    let table =
        with_plain_object_columns(table, name).map_err(|e| format!("{name} columns: {e}"))?;
    let table = with_tableoid(table, catalog_relation_oid(name))
        .map_err(|e| format!("{name} tableoid: {e}"))?;
    register_syscat_table(provider, name, table)
}

/// Register a `MemTable` (one `(schema, batch)`) under a synthetic schema provider.
fn register_syscat_table(
    provider: &Arc<MemorySchemaProvider>,
    name: &str,
    table: (SchemaRef, RecordBatch),
) -> Result<(), String> {
    let (schema, batch) = table;
    let mut mem = MemTable::try_new(schema.clone(), vec![vec![batch]])
        .map_err(|e| format!("{name} memtable: {e}"))?;
    if let Some(constraints) = catalog_primary_key(name, &schema)? {
        mem = mem.with_constraints(constraints);
    }
    provider
        .register_table(name.to_string(), Arc::new(mem))
        .map_err(|e| format!("register {name}: {e}"))?;
    Ok(())
}

/// The natural key of a catalog relation, as column names — the same keys
/// PostgreSQL's own catalogs carry. Declared as a `PRIMARY KEY` constraint on
/// the registered `MemTable` so DataFusion derives functional dependencies
/// from it: a correlated scalar subquery that filters on the key (the
/// `WHERE ftrelid = c.oid` shape in pg_dump's catalog queries) then proves
/// at-most-one-row through the scan's functional dependencies and passes the
/// analyzer's executable-plan check — instead of being refused before the
/// `ScalarSubqueryToJoin` decorrelation optimizer can run.
/// (MEDULLA-DURABLE-KERNEL-R035.2)
fn catalog_key_columns(name: &str) -> &'static [&'static str] {
    match name {
        // pg_dump's `getSchemaData` correlates on `pg_foreign_table.ftrelid`,
        // `getDatabaseConfig` on `pg_tablespace.oid`, and `getTypes` on
        // `pg_class.oid` (typrelkind) and `pg_type.oid` (typelem/isarray).
        // The others listed are keyed by `oid` in PostgreSQL's own catalogs.
        "pg_foreign_table" => &["ftrelid"],
        "pg_attribute" => &["attrelid", "attnum"],
        "pg_namespace"
        | "pg_roles"
        | "pg_class"
        | "pg_type"
        | "pg_proc"
        | "pg_database"
        | "pg_constraint"
        | "pg_tablespace"
        | "pg_foreign_server"
        | "pg_foreign_data_wrapper" => &["oid"],
        _ => &[],
    }
}

/// The declared `PRIMARY KEY` for a catalog relation, or `None` when the
/// relation carries no declared key. Fails loudly when a declared key column
/// is missing from the relation's schema — a key that does not exist would
/// silently stop being enforced.
fn catalog_primary_key(name: &str, schema: &SchemaRef) -> Result<Option<Constraints>, String> {
    let columns = catalog_key_columns(name);
    if columns.is_empty() {
        return Ok(None);
    }
    let indices = columns
        .iter()
        .map(|column| {
            schema
                .index_of(column)
                .map_err(|e| format!("{name}: catalog key column `{column}` missing: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(Constraints::new_unverified(vec![
        Constraint::PrimaryKey(indices),
    ])))
}

/// The stored catalog state the synthetic system views are built from.
#[derive(Clone, Copy)]
pub struct SystemCatalogInputs<'a> {
    /// The user relations (name and schema) the catalogs list besides `nodes` and `edges`.
    pub user_relations: &'a [(String, SchemaRef)],
    /// The durable views (name and definition) the catalogs list.
    pub views: &'a [(String, String)],
    /// The stored SQL functions `pg_proc` and `routines` list.
    pub functions: &'a [StoredFunction],
    /// The property graphs `property_graphs` and `pg_element_tables` list.
    pub property_graphs: &'a [PropertyGraphCatalogRecord],
    /// The graph the statement runs in, which scopes the catalog's tenant-visible rows.
    pub statement_graph: Option<&'a str>,
    /// The table schemas the constraint, column and key views derive from.
    pub tables: &'a [TableSchema],
    /// The secondary indexes `pg_index` lists.
    pub secondary_indexes: &'a [SecondaryIndexSpec],
    /// The sessions `pg_stat_activity` and `pg_stat_database` answer from.
    pub sessions: &'a [PgStatActivityRow],
}

/// Register the synthetic `pg_catalog` + `information_schema` system views and the
/// catalog scalar functions into `ctx` (CONCEPT:MEDULLA-KG.query.route-create-view-create, extending CONCEPT:MEDULLA-KG.query.datafusion),
/// synthesized from the live relations (`nodes`/`edges`/user tables), the durable views,
/// and the MEDULLA-118 SQL functions. Called ONCE per built context, AFTER the durable views
/// are registered (so views appear with their real columns). DataFusion's native
/// `information_schema` is disabled by the exec builder; this fully replaces it.
pub async fn register_system_catalogs(
    ctx: &SessionContext,
    nodes_schema: &SchemaRef,
    edges_schema: &SchemaRef,
    inputs: &SystemCatalogInputs<'_>,
) -> Result<(), String> {
    let SystemCatalogInputs {
        user_relations,
        views,
        functions,
        property_graphs,
        statement_graph,
        tables,
        secondary_indexes,
        sessions,
    } = *inputs;
    let rels = collect_relations(ctx, nodes_schema, edges_schema, user_relations, views).await;

    let constraints = constraint_rows(tables);

    let catalog = ctx
        .catalog("datafusion")
        .ok_or_else(|| "default catalog 'datafusion' missing".to_string())?;

    // pg_catalog.*
    let pg_schema = Arc::new(MemorySchemaProvider::new());
    register_pg_catalog_table(&pg_schema, "pg_namespace", pg_namespace_batch()?)?;
    register_pg_catalog_table(&pg_schema, "pg_roles", pg_roles_batch()?)?;
    register_pg_catalog_table(&pg_schema, "pg_class", pg_class_batch(&rels)?)?;
    register_pg_catalog_table(&pg_schema, "pg_attribute", pg_attribute_batch(&rels)?)?;
    register_pg_catalog_table(&pg_schema, "pg_type", pg_type_batch()?)?;
    register_pg_catalog_table(
        &pg_schema,
        "pg_index",
        pg_index_batch(&rels, secondary_indexes)?,
    )?;
    register_pg_catalog_table(
        &pg_schema,
        "pg_constraint",
        pg_constraint_batch(&rels, &constraints)?,
    )?;
    for (name, columns) in shaped_empty_pg_catalog() {
        register_pg_catalog_table(&pg_schema, name, empty_catalog_batch(name, &columns)?)?;
    }
    register_pg_catalog_table(
        &pg_schema,
        "pg_stat_activity",
        pg_stat_activity_batch(sessions)?,
    )?;
    register_pg_catalog_table(
        &pg_schema,
        "pg_stat_database",
        pg_stat_database_batch(sessions)?,
    )?;
    register_pg_catalog_table(&pg_schema, "pg_proc", pg_proc_batch(functions)?)?;
    // A view in Postgres, so it registers without the `tableoid` stamp the
    // catalog relations carry.
    register_syscat_table(&pg_schema, "pg_views", pg_views_batch(views)?)?;
    register_pg_catalog_table(&pg_schema, "pg_database", pg_database_batch()?)?;
    register_pg_catalog_table(&pg_schema, "pg_settings", pg_settings_batch()?)?;
    // `pg_catalog` is on every Postgres search path, so a client may name any of its relations
    // bare (`pg_dump` names `pg_extension` and `pg_namespace` so). A table of the same name in
    // `public` keeps its own meaning.
    if let Some(public) = catalog.schema("public") {
        for name in pg_schema.table_names() {
            if public.table_exist(&name) {
                continue;
            }
            if let Some(table) = pg_schema
                .table(&name)
                .await
                .map_err(|e| format!("read {name}: {e}"))?
            {
                public
                    .register_table(name.clone(), table)
                    .map_err(|e| format!("register {name}: {e}"))?;
            }
        }
    }
    catalog
        .register_schema("pg_catalog", pg_schema)
        .map_err(|e| format!("register pg_catalog schema: {e}"))?;

    // information_schema.*
    let info_schema = Arc::new(MemorySchemaProvider::new());
    register_syscat_table(&info_schema, "schemata", info_schemata_batch()?)?;
    register_syscat_table(&info_schema, "tables", info_tables_batch(&rels)?)?;
    register_syscat_table(&info_schema, "columns", info_columns_batch(&rels)?)?;
    register_syscat_table(&info_schema, "views", info_views_batch(views)?)?;
    register_syscat_table(&info_schema, "routines", info_routines_batch(functions)?)?;
    register_syscat_table(
        &info_schema,
        "property_graphs",
        info_property_graphs_batch(property_graphs)?,
    )?;
    register_syscat_table(
        &info_schema,
        "pg_element_tables",
        info_pg_element_tables_batch(property_graphs)?,
    )?;
    register_syscat_table(
        &info_schema,
        "key_column_usage",
        info_key_column_usage_batch(&constraints)?,
    )?;
    register_syscat_table(
        &info_schema,
        "table_constraints",
        info_table_constraints_batch(&constraints)?,
    )?;
    catalog
        .register_schema("information_schema", info_schema)
        .map_err(|e| format!("register information_schema schema: {e}"))?;

    // medulla_catalog.matviews — the published view status board
    // (MEDULLA-INCREMENTAL-VIEWS-R005.3). A statement runs over one graph the caller was
    // already admitted to read (the request boundary authorizes it and row-level security
    // filtered the view), so the caller sees only the views over that graph. A statement
    // with no graph sees none: it fails closed.
    let statuses = medulla_core::view_status::snapshot()
        .into_iter()
        .filter(|s| statement_graph == Some(s.graph.as_str()))
        .collect::<Vec<_>>();
    let matviews_schema = Arc::new(MemorySchemaProvider::new());
    register_syscat_table(
        &matviews_schema,
        "matviews",
        super::catalog_matviews::matviews_batch(&statuses)?,
    )?;
    catalog
        .register_schema("medulla_catalog", matviews_schema)
        .map_err(|e| format!("register medulla_catalog schema: {e}"))?;

    // Catalog scalar functions drivers probe on connect / while reflecting.
    ctx.register_udf(const_string_udf(
        "version",
        "PostgreSQL 16.6 (medulla pgwire) on x86_64-epistemic, compiled by rustc",
    ));
    ctx.register_udf(const_string_udf("current_schema", "public"));
    ctx.register_udf(const_string_udf("current_database", "medulla"));
    ctx.register_udf(const_string_udf("current_user", "epistemic"));
    ctx.register_udf(const_string_udf("session_user", "epistemic"));
    // Reflect helpers — sensible constants where full fidelity isn't feasible.
    ctx.register_udf(ScalarUDF::from(PgTableIsVisibleUdf::default()));
    ctx.register_udf(ScalarUDF::from(FormatTypeUdf::default()));
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new("obj_description", None)));
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new("col_description", None)));
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new(
        "shobj_description",
        None,
    )));
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new("pg_get_expr", Some(""))));
    // MEDULLA-DURABLE-KERNEL-R035.2: `pg_dump` opens with `SELECT pg_catalog.set_config('search_path',
    // '', false)`. The engine has one visible schema, so the call answers the empty path it set.
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new("set_config", Some(""))));
    // `pg_dump` asks whether the server is a standby before it reads the catalog; this engine
    // is always a primary.
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new(
        "pg_is_in_recovery",
        Some("f"),
    )));
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new(
        "pg_get_userbyid",
        Some("epistemic"),
    )));
    // MEDULLA-DURABLE-KERNEL-R035.2: `pg_dump` writes the constraint and index
    // definitions `pg_get_constraintdef`/`pg_get_indexdef` answer into the archive and
    // `pg_restore` replays them, so both answer the engine's own DDL spelling from the
    // stored constraints and indexes.
    ctx.register_udf(ScalarUDF::from(PgGetConstraintdefUdf::new(
        constraints.clone(),
    )));
    let index_defs = secondary_indexes
        .iter()
        .filter(|i| relation_oid(&rels, &i.table) != 0)
        .enumerate()
        .map(|(idx, spec)| PgIndexDefRow {
            indexrelid: INDEX_OID_BASE + idx as i32,
            name: spec.name.clone(),
            table: spec.table.clone(),
            unique: spec.unique,
            columns: spec
                .columns
                .iter()
                .map(|c| {
                    (
                        c.name.clone(),
                        matches!(c.order, medulla_tables::index::SecondaryIndexOrder::Desc),
                    )
                })
                .collect(),
        })
        .collect();
    ctx.register_udf(ScalarUDF::from(PgGetIndexdefUdf::new(index_defs)));
    // MEDULLA-DURABLE-KERNEL-R035.2: `quote_ident`/`quote_literal` render the catalog's
    // text columns as replayable SQL; `current_schemas` answers the one search path the
    // engine has; `pg_options_to_table` shapes the engine's empty option lists.
    ctx.register_udf(ScalarUDF::from(QuoteIdentUdf::default()));
    ctx.register_udf(ScalarUDF::from(QuoteLiteralUdf::default()));
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new(
        "current_schemas",
        Some("{public}"),
    )));
    ctx.register_udtf("pg_options_to_table", Arc::new(PgOptionsToTableFunc));
    // MEDULLA-DURABLE-KERNEL-R035.2: the catalog functions a dump client calls while
    // it reflects. The engine serves no type I/O, rules, views-as-dump-items, extended
    // statistics, partition keys or procedural-language bodies, so each answers the
    // empty text; `pg_encoding_to_char` answers the one encoding the catalog reports.
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new(
        "pg_encoding_to_char",
        Some("UTF8"),
    )));
    for name in [
        "pg_get_triggerdef",
        "pg_get_viewdef",
        "pg_get_statisticsobjdef",
        "pg_get_partkeydef",
        "pg_get_ruledef",
        "pg_get_function_arguments",
        "pg_get_function_identity_arguments",
        "pg_get_function_result",
        "pg_get_function_sqlbody",
    ] {
        ctx.register_udf(ScalarUDF::from(ConstTextUdf::new(name, Some(""))));
    }
    // MEDULLA-DURABLE-KERNEL-R035.2: `pg_dump` asks for the default ACL of every
    // catalog object it reads (`acldefault('n', n.nspowner)` and friends). The
    // engine holds no per-object access list, so the default ACL is always NULL:
    // no grant differs from a default that does not exist.
    ctx.register_udf(ScalarUDF::from(ConstTextUdf::new("acldefault", None)));

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R035.3.2
    #[test]
    fn statement_start_from_idle_reaches_active() {
        assert_eq!(
            ActivityState::Idle
                .apply(ActivityEvent::StatementStart, false)
                .unwrap(),
            ActivityState::Active
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.3.2
    #[test]
    fn statement_start_from_idle_in_transaction_reaches_active() {
        assert_eq!(
            ActivityState::IdleInTransaction
                .apply(ActivityEvent::StatementStart, true)
                .unwrap(),
            ActivityState::Active
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.3.2
    #[test]
    fn statement_end_from_active_returns_to_idle_outside_a_transaction() {
        assert_eq!(
            ActivityState::Active
                .apply(ActivityEvent::StatementEnd, false)
                .unwrap(),
            ActivityState::Idle
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.3.2
    #[test]
    fn statement_end_from_active_returns_to_idle_in_transaction() {
        assert_eq!(
            ActivityState::Active
                .apply(ActivityEvent::StatementEnd, true)
                .unwrap(),
            ActivityState::IdleInTransaction
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.3.2
    #[test]
    fn statement_end_from_idle_is_refused() {
        // A session that never began a statement has no StatementEnd edge out of
        // Idle: the typed refusal names the machine, the state and the event.
        let refused = ActivityState::Idle
            .apply(ActivityEvent::StatementEnd, false)
            .unwrap_err();
        assert_eq!(refused.machine, "activity_session");
        assert_eq!(refused.from, "idle");
        assert_eq!(refused.event, "statement_end");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn the_type_and_view_batches_build_at_the_shapes_the_clients_read() {
        // The dump client's type TOC and the federation view catalog read name
        // these shapes; a batch that no longer builds fails the engine's start,
        // not a single query, so it is bounded here.
        let (schema, batch) = pg_type_batch().unwrap();
        for name in ["typacl", "typowner", "typisdefined"] {
            assert!(
                schema.column_with_name(name).is_some(),
                "pg_type lacks {name}"
            );
        }
        assert_eq!(batch.num_columns(), schema.fields().len());
        let (schema, batch) = pg_views_batch(&[("v".to_string(), "SELECT 1".to_string())]).unwrap();
        assert_eq!(
            schema.fields().len(),
            4,
            "pg_views shapes schemaname, viewname, viewowner and definition"
        );
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(batch.num_columns(), schema.fields().len());
    }
}
