//! Raw catalog read of a live PostgreSQL server (MEDULLA-UNIFIED-DATA-PLANE-R013.1).
//!
//! One pool of at most `pool_size` connections reads the version and the tables, columns, primary
//! and unique keys, foreign keys and view definitions (`pg_views`) of the allowed schemas. Every value comes
//! back as plain text; the catalog assembly is `medulla_plan::postgres_catalog`. Errors carry no
//! DSN.

use std::collections::HashMap;
use std::time::Duration;

use medulla_federation_foreign_sources::sql_target::SqlTarget;
use sqlx::{PgPool, Row};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// One column of a base table; `udt` is the type name as `pg_catalog` spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PgColumn {
    /// The `schema` value.
    pub schema: String,
    /// The `table` value.
    pub table: String,
    /// The `name` value.
    pub name: String,
    /// The `udt` value.
    pub udt: String,
    /// The `nullable` value.
    pub nullable: bool,
}

/// One column of a primary key or unique constraint, in key order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PgKeyColumn {
    /// The `schema` value.
    pub schema: String,
    /// The `table` value.
    pub table: String,
    /// The `constraint` value.
    pub constraint: String,
    /// The `primary` value.
    pub primary: bool,
    /// The `column` value.
    pub column: String,
}

/// One column of a foreign key, in key order, with the referenced column it points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PgForeignKeyColumn {
    /// The schema of the referencing table.
    pub schema: String,
    /// The referencing table.
    pub table: String,
    /// The constraint name.
    pub constraint: String,
    /// The referencing column.
    pub column: String,
    /// The schema of the referenced table.
    pub referenced_schema: String,
    /// The referenced table.
    pub referenced_table: String,
    /// The referenced column.
    pub referenced_column: String,
}

/// One view and its definition SQL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PgView {
    /// The `schema` value.
    pub schema: String,
    /// The `name` value.
    pub name: String,
    /// The `definition` value.
    pub definition: String,
}

/// What one read of the server's catalog returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PgCatalogRows {
    /// The text of `SHOW server_version`.
    pub version: String,
    /// `(schema, name)` of every base table.
    pub tables: Vec<(String, String)>,
    /// The `columns` value.
    pub columns: Vec<PgColumn>,
    /// The `keys` value.
    pub keys: Vec<PgKeyColumn>,
    /// Every column of every foreign key, in key order.
    pub foreign_keys: Vec<PgForeignKeyColumn>,
    /// The `views` value.
    pub views: Vec<PgView>,
}

const SYSTEM_SCHEMAS: &str = "('pg_catalog', 'information_schema')";

async fn rows(
    pool: &PgPool,
    sql: &str,
    schemas: &[String],
) -> Result<Vec<sqlx::postgres::PgRow>, String> {
    let query = sqlx::query(sqlx::AssertSqlSafe(sql.to_string())).bind(schemas.to_vec());
    tokio::time::timeout(READ_TIMEOUT, query.fetch_all(pool))
        .await
        .map_err(|_| "federation: postgres catalog read timed out".to_string())?
        // The server's own answer travels with the refusal: a catalog read that
        // fails names the statement the server refused and why (MEDULLA-DURABLE-KERNEL-R035.2).
        .map_err(|e| format!("federation: postgres catalog read failed: {e}"))
}

/// A read whose query names no parameters — the scope binding of [`rows`] is the
/// only parameter those queries carry.
async fn rows_unbound(pool: &PgPool, sql: &str) -> Result<Vec<sqlx::postgres::PgRow>, String> {
    let query = sqlx::query(sqlx::AssertSqlSafe(sql.to_string()));
    tokio::time::timeout(READ_TIMEOUT, query.fetch_all(pool))
        .await
        .map_err(|_| "federation: postgres catalog read timed out".to_string())?
        .map_err(|e| format!("federation: postgres catalog read failed: {e}"))
}

/// The text form of a pg `int2[]` (`{1,2}`): a real server's array answers it
/// through `::text`, the catalog column that stores the key answers it as text.
fn pg_int2_array(literal: &str) -> Result<Vec<i32>, String> {
    let trimmed = literal.trim();
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| "federation: postgres catalog column undecodable".to_string())?;
    if inner.trim().is_empty() {
        return Ok(Vec::new());
    }
    inner
        .split(',')
        .map(|part| {
            part.trim()
                .parse::<i32>()
                .map_err(|_| "federation: postgres catalog column undecodable".to_string())
        })
        .collect()
}

fn text(row: &sqlx::postgres::PgRow, index: usize) -> Result<String, String> {
    row.try_get::<Option<String>, _>(index)
        .map(Option::unwrap_or_default)
        .map_err(|_| "federation: postgres catalog column undecodable".to_string())
}

/// The scope filter: the listed schemas, or every non-system schema when the list is empty.
fn scope(column: &str) -> String {
    format!(
        "(cardinality($1::text[]) = 0 AND {column} NOT IN {SYSTEM_SCHEMAS} AND {column} NOT LIKE 'pg\\_%' \
         OR {column} = ANY($1::text[]))"
    )
}

/// The catalog column read, scope filter already injected. The outputs answer
/// through `::text` (a real server's typed column and the engine's text column
/// answer the same shape) and the order is positional: a bare-column `ORDER BY`
/// over a cast projection adds a second projection under the cast's own name,
/// which the planner refuses ("projections require unique expression names").
fn columns_query(filter: &str) -> String {
    format!(
        "SELECT table_schema::text, table_name::text, column_name::text, udt_name::text, \
         is_nullable::text FROM information_schema.columns WHERE {filter} \
         ORDER BY 1, 2, ordinal_position"
    )
}

/// The key-column read (primary keys and uniques), scope filter already injected;
/// the same positional order for the same reason as [`columns_query`].
fn keys_query(filter: &str) -> String {
    format!(
        "SELECT k.table_schema::text, k.table_name::text, k.constraint_name::text, \
         t.constraint_type::text, k.column_name::text \
         FROM information_schema.key_column_usage k \
         JOIN information_schema.table_constraints t \
           ON t.constraint_schema = k.constraint_schema AND t.constraint_name = k.constraint_name \
          AND t.table_schema = k.table_schema AND t.table_name = k.table_name \
         WHERE t.constraint_type IN ('PRIMARY KEY', 'UNIQUE') AND {filter} \
         ORDER BY 1, 2, 3, k.ordinal_position"
    )
}

/// Read the catalog of `schemas` through a pool of at most `pool_size` connections.
pub async fn read_pg_catalog(
    target: &SqlTarget,
    schemas: &[String],
    pool_size: u32,
) -> Result<PgCatalogRows, String> {
    let pool = target
        .postgres_pool(pool_size, CONNECT_TIMEOUT)
        .await
        .map_err(|failure| failure.refusal("postgres"))?;
    let result = read_with(&pool, schemas).await;
    pool.close().await;
    result
}

async fn read_with(pool: &PgPool, schemas: &[String]) -> Result<PgCatalogRows, String> {
    let mut out = PgCatalogRows {
        version: sqlx::query_scalar::<_, String>("SHOW server_version")
            .fetch_one(pool)
            .await
            .map_err(|_| "federation: postgres version unavailable".to_string())?,
        ..PgCatalogRows::default()
    };
    for row in rows(
        pool,
        &format!(
            "SELECT table_schema::text, table_name::text FROM information_schema.tables \
             WHERE table_type = 'BASE TABLE' AND {} ORDER BY 1, 2",
            scope("table_schema")
        ),
        schemas,
    )
    .await?
    {
        out.tables.push((text(&row, 0)?, text(&row, 1)?));
    }
    let columns_sql = columns_query(&scope("table_schema"));
    for row in rows(pool, &columns_sql, schemas).await? {
        out.columns.push(PgColumn {
            schema: text(&row, 0)?,
            table: text(&row, 1)?,
            name: text(&row, 2)?,
            udt: text(&row, 3)?,
            nullable: text(&row, 4)?.eq_ignore_ascii_case("YES"),
        });
    }
    let keys_sql = keys_query(&scope("k.table_schema"));
    for row in rows(pool, &keys_sql, schemas).await? {
        out.keys.push(PgKeyColumn {
            schema: text(&row, 0)?,
            table: text(&row, 1)?,
            constraint: text(&row, 2)?,
            primary: text(&row, 3)? == "PRIMARY KEY",
            column: text(&row, 4)?,
        });
    }
    // Foreign keys: the constraint rows and the column names are read as plain
    // text and joined here. The unnest-with-ordinality form a previous read sent
    // is a PostgreSQL planner feature the engine serving its own catalog does not
    // have, and `::text` over `conkey`/`confkey` answers the same `{1,2}` literal
    // from a real server's int2[] and from the engine's text column
    // (MEDULLA-DURABLE-KERNEL-R035.2).
    let mut attributes: HashMap<(String, i32), String> = HashMap::new();
    for row in rows_unbound(
        pool,
        "SELECT attrelid::text, attnum::text, attname::text FROM pg_attribute WHERE attnum > 0",
    )
    .await?
    {
        let relation = text(&row, 0)?;
        let number: i32 = text(&row, 1)?
            .parse()
            .map_err(|_| "federation: postgres catalog column undecodable".to_string())?;
        attributes.insert((relation, number), text(&row, 2)?);
    }
    for row in rows(
        pool,
        &format!(
            "SELECT ns.nspname::text, cl.relname::text, c.conname::text, \
             c.conrelid::text, c.confrelid::text, c.conkey::text, c.confkey::text, \
             fns.nspname::text, fcl.relname::text \
             FROM pg_constraint c \
             JOIN pg_class cl ON cl.oid = c.conrelid \
             JOIN pg_namespace ns ON ns.oid = cl.relnamespace \
             JOIN pg_class fcl ON fcl.oid = c.confrelid \
             JOIN pg_namespace fns ON fns.oid = fcl.relnamespace \
             WHERE c.contype = 'f' AND {} \
             ORDER BY 1, 2, 3",
            scope("ns.nspname::text")
        ),
        schemas,
    )
    .await?
    {
        let schema = text(&row, 0)?;
        let table = text(&row, 1)?;
        let constraint = text(&row, 2)?;
        let referencing = text(&row, 3)?;
        let referenced = text(&row, 4)?;
        let keys = pg_int2_array(&text(&row, 5)?)?;
        let referenced_keys = pg_int2_array(&text(&row, 6)?)?;
        if keys.len() != referenced_keys.len() {
            return Err(format!(
                "federation: postgres catalog column undecodable: foreign key {} has {} referencing and {} referenced key columns",
                constraint,
                keys.len(),
                referenced_keys.len()
            ));
        }
        let referenced_schema = text(&row, 7)?;
        let referenced_table = text(&row, 8)?;
        for (attnum, fattnum) in keys.iter().zip(&referenced_keys) {
            let column = attributes
                .get(&(referencing.clone(), *attnum))
                .cloned()
                .ok_or_else(|| "federation: postgres catalog column undecodable".to_string())?;
            let referenced_column = attributes
                .get(&(referenced.clone(), *fattnum))
                .cloned()
                .ok_or_else(|| "federation: postgres catalog column undecodable".to_string())?;
            out.foreign_keys.push(PgForeignKeyColumn {
                schema: schema.clone(),
                table: table.clone(),
                constraint: constraint.clone(),
                column,
                referenced_schema: referenced_schema.clone(),
                referenced_table: referenced_table.clone(),
                referenced_column,
            });
        }
    }
    for row in rows(
        pool,
        &format!(
            "SELECT schemaname::text, viewname::text, definition::text FROM pg_views \
             WHERE {} ORDER BY 1, 2",
            scope("schemaname")
        ),
        schemas,
    )
    .await?
    {
        out.views.push(PgView {
            schema: text(&row, 0)?,
            name: text(&row, 1)?,
            definition: text(&row, 2)?,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R013.1
    #[tokio::test]
    async fn an_unreachable_server_is_an_error_without_the_dsn() {
        let allow =
            medulla_federation_foreign_sources::federation_ssrf::OutboundAllow::from_entries([
                "127.0.0.1:1",
            ]);
        let target = SqlTarget::check("postgres://user:secret@127.0.0.1:1/db", &allow) // sanitizer:ignore - test placeholder DSN
            .expect("an allowed address");
        let error = read_pg_catalog(&target, &[], 1).await.unwrap_err();
        assert!(error.starts_with("federation: postgres connection"));
        assert!(!error.contains("secret"));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R013.1
    #[test]
    fn scope_keeps_system_schemas_out_of_an_empty_list() {
        let filter = scope("s");
        assert!(filter.contains("cardinality($1::text[]) = 0"));
        assert!(filter.contains("'pg_catalog'"));
        assert!(filter.contains("s = ANY($1::text[])"));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn the_key_array_answers_the_pg_text_form_and_refuses_other_shapes() {
        assert_eq!(pg_int2_array("{1,2}").unwrap(), vec![1, 2]);
        assert_eq!(pg_int2_array(" { 1 , 2 } ").unwrap(), vec![1, 2]);
        assert_eq!(pg_int2_array("{}").unwrap(), Vec::<i32>::new());
        assert!(pg_int2_array("1,2").is_err());
        assert!(pg_int2_array("{1,x}").is_err());
        assert!(pg_int2_array("").is_err());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn the_catalog_reads_order_positionally_so_the_casts_keep_unique_names() {
        // A bare-column ORDER BY over a `::text` cast projection adds a second
        // projection under the cast's own name, and the planner refuses the
        // duplicate ("projections require unique expression names"); the
        // positional form names no expression, so it cannot collide.
        let columns = columns_query("table_schema = ANY($1)");
        assert!(
            columns.contains("ORDER BY 1, 2, ordinal_position"),
            "{columns}"
        );
        let keys = keys_query("k.table_schema = ANY($1)");
        assert!(
            keys.contains("ORDER BY 1, 2, 3, k.ordinal_position"),
            "{keys}"
        );
    }
}
