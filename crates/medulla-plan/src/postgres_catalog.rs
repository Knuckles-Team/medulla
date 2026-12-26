//! Live PostgreSQL catalog read (MEDULLA-UNIFIED-DATA-PLANE-R013.1).
//!
//! [`read_catalog`] reads the catalog of a registered source through
//! `medulla_federation::pg_introspect` and assembles the typed, hashed
//! [`AttachedCatalogGraph`] of MEDULLA-UNIFIED-DATA-PLANE-R003.1, views included
//! (MEDULLA-UNIFIED-DATA-PLANE-R763.7). It runs in the probe job of R014.2.3, never in the
//! registration write.

use std::collections::BTreeMap;

use medulla_catalog_source_types::lineage::LineageDialect;
use medulla_federation::pg_introspect::{read_pg_catalog, PgCatalogRows};
use {
    medulla_catalog_source_types::attached_catalog::AttachedCatalogGraph,
    medulla_catalog_source_types::attached_catalog::CatalogColumn,
    medulla_catalog_source_types::attached_catalog::CatalogConstraint,
    medulla_catalog_source_types::attached_catalog::CatalogConstraintKind,
    medulla_catalog_source_types::attached_catalog::CatalogReference,
    medulla_catalog_source_types::attached_catalog::CatalogTable,
    medulla_catalog_source_types::attached_catalog::CatalogView,
};

use crate::mysql_catalog::{refuse, CatalogRefusal, CATALOG_VERSION, SOURCE_UNAVAILABLE};

/// Assemble the typed catalog from one catalog read. Pure. A view's definition over
/// `max_sql_bytes` is kept as a gap ([`CatalogView::bounded`]).
pub fn build_catalog(
    rows: &PgCatalogRows,
    max_sql_bytes: usize,
) -> Result<AttachedCatalogGraph, CatalogRefusal> {
    let mut tables: BTreeMap<(String, String), CatalogTable> = rows
        .tables
        .iter()
        .map(|(schema, name)| {
            (
                (schema.clone(), name.clone()),
                CatalogTable {
                    schema: schema.clone(),
                    name: name.clone(),
                    columns: Vec::new(),
                    constraints: Vec::new(),
                },
            )
        })
        .collect();
    for column in &rows.columns {
        // A view's column belongs to its `CatalogView`, not to a table.
        if let Some(table) = tables.get_mut(&(column.schema.clone(), column.table.clone())) {
            table.columns.push(CatalogColumn {
                name: column.name.clone(),
                type_name: column.udt.clone(),
                nullable: column.nullable,
            });
        }
    }
    let mut keyed: BTreeMap<(String, String, String), CatalogConstraint> = BTreeMap::new();
    for key in &rows.keys {
        keyed
            .entry((
                key.schema.clone(),
                key.table.clone(),
                key.constraint.clone(),
            ))
            .or_insert_with(|| CatalogConstraint {
                name: key.constraint.clone(),
                kind: if key.primary {
                    CatalogConstraintKind::PrimaryKey
                } else {
                    CatalogConstraintKind::Unique
                },
                columns: Vec::new(),
                references: None,
            })
            .columns
            .push(key.column.clone());
    }
    for ((schema, table, _), constraint) in keyed {
        if let Some(table) = tables.get_mut(&(schema, table)) {
            table.constraints.push(constraint);
        }
    }
    // A foreign key is a constraint of the referencing table that names the table it
    // points at, so the schema context can answer the join from both sides.
    let mut foreign: BTreeMap<(String, String, String), CatalogConstraint> = BTreeMap::new();
    for key in &rows.foreign_keys {
        let entry = foreign
            .entry((
                key.schema.clone(),
                key.table.clone(),
                key.constraint.clone(),
            ))
            .or_insert_with(|| CatalogConstraint {
                name: key.constraint.clone(),
                kind: CatalogConstraintKind::ForeignKey,
                columns: Vec::new(),
                references: Some(CatalogReference {
                    schema: key.referenced_schema.clone(),
                    table: key.referenced_table.clone(),
                    columns: Vec::new(),
                }),
            });
        entry.columns.push(key.column.clone());
        if let Some(reference) = entry.references.as_mut() {
            reference.columns.push(key.referenced_column.clone());
        }
    }
    for ((schema, table, _), constraint) in foreign {
        if let Some(table) = tables.get_mut(&(schema, table)) {
            table.constraints.push(constraint);
        }
    }
    let views = rows
        .views
        .iter()
        .map(|view| {
            CatalogView::bounded(
                &view.schema,
                &view.name,
                LineageDialect::Postgres,
                &view.definition,
                max_sql_bytes,
            )
        })
        .collect();
    let graph = AttachedCatalogGraph {
        tables: tables.into_values().collect(),
        views,
        version: CATALOG_VERSION,
    };
    graph
        .validate()
        .map_err(|duplicate| refuse(SOURCE_UNAVAILABLE, duplicate.to_string()))?;
    Ok(graph)
}

/// Read the live catalog of the PostgreSQL source at `dsn`, after the shared outbound gate.
/// `schemas` is the allowed scope (empty reads every non-system schema); `pool_size` is
/// `foreign.mysql.pool_size`'s sibling bound, clamped to 1..=64.
pub async fn read_catalog(
    dsn: &str,
    schemas: &[String],
    pool_size: u32,
    allow: &medulla_federation_foreign_sources::federation_ssrf::OutboundAllow,
) -> Result<AttachedCatalogGraph, CatalogRefusal> {
    let target = medulla_federation_foreign_sources::sql_target::SqlTarget::check(dsn, allow)
        .map_err(|e| refuse(SOURCE_UNAVAILABLE, e))?;
    let rows = read_pg_catalog(&target, schemas, pool_size.clamp(1, 64))
        .await
        .map_err(|e| refuse(SOURCE_UNAVAILABLE, e))?;
    build_catalog(
        &rows,
        medulla_federation::sql_analysis::lineage_max_sql_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_federation::pg_introspect::{PgColumn, PgForeignKeyColumn, PgKeyColumn, PgView};

    fn rows() -> PgCatalogRows {
        let column = |table: &str, name: &str| PgColumn {
            schema: "public".into(),
            table: table.into(),
            name: name.into(),
            udt: "int4".into(),
            nullable: false,
        };
        PgCatalogRows {
            version: "16.2".into(),
            tables: vec![("public".into(), "orders".into())],
            columns: vec![
                column("orders", "id"),
                column("orders", "amount"),
                column("big_orders", "id"),
            ],
            keys: vec![PgKeyColumn {
                schema: "public".into(),
                table: "orders".into(),
                constraint: "orders_pkey".into(),
                primary: true,
                column: "id".into(),
            }],
            foreign_keys: vec![PgForeignKeyColumn {
                schema: "public".into(),
                table: "orders".into(),
                constraint: "orders_customer_fkey".into(),
                column: "id".into(),
                referenced_schema: "public".into(),
                referenced_table: "customers".into(),
                referenced_column: "id".into(),
            }],
            views: vec![PgView {
                schema: "public".into(),
                name: "big_orders".into(),
                definition: " SELECT orders.id FROM orders WHERE orders.amount > 100;".into(),
            }],
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R013.1, MEDULLA-UNIFIED-DATA-PLANE-R763.7
    #[test]
    fn the_catalog_holds_tables_keys_and_view_definitions() {
        let graph = build_catalog(&rows(), 1_048_576).unwrap();
        assert_eq!(graph.tables.len(), 1);
        assert_eq!(
            graph.tables[0].columns.len(),
            2,
            "a view column is not a table column"
        );
        assert_eq!(
            graph.tables[0].constraints[0].kind,
            CatalogConstraintKind::PrimaryKey
        );
        // A foreign key names the table it points at, so a join can be answered from
        // both sides.
        let foreign = &graph.tables[0].constraints[1];
        assert_eq!(foreign.kind, CatalogConstraintKind::ForeignKey);
        assert_eq!(
            foreign.references,
            Some(CatalogReference {
                schema: "public".into(),
                table: "customers".into(),
                columns: vec!["id".into()],
            })
        );
        assert_eq!(graph.views.len(), 1);
        assert_eq!(graph.views[0].dialect, LineageDialect::Postgres);
        assert!(graph.views[0].definition_sql.contains("orders.amount"));
        let gapped = build_catalog(&rows(), 10).unwrap();
        assert!(gapped.views[0].definition_gap);
        assert!(gapped.views[0].definition_sql.is_empty());
    }
}
