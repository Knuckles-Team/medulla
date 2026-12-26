//! Profile reads against an attached Postgres or MySQL-family source
//! (MEDULLA-UNIFIED-DATA-PLANE-R761.2, R761.3).
//!
//! The `DatasetProfile` job pushes one aggregate statement per column and reads a bounded
//! sample of the column's values. Both statements cast every value to text on the
//! source, so a profile records the source's own rendering of each value. A connection
//! that does not open within `timeout` is a refusal, never a hang.

use std::time::Duration;

use medulla_federation_foreign_sources::sql_target::SqlAddress;

/// The four values of one pushed aggregate: `COUNT(*)`, `COUNT(column)`, and the
/// text-cast `MIN` and `MAX`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileAggregate {
    /// Rows of the dataset.
    pub rows: u64,
    /// Non-null values of the column.
    pub non_null: u64,
    /// Smallest value, cast to text by the source.
    pub min: Option<String>,
    /// Largest value, cast to text by the source.
    pub max: Option<String>,
}

fn is_postgres(dsn: &str) -> bool {
    dsn.starts_with("postgres://") || dsn.starts_with("postgresql://")
}

fn is_mysql(dsn: &str) -> bool {
    dsn.starts_with("mysql://") || dsn.starts_with("mariadb://")
}

/// The refusal of a source that could not be read, naming the cause the driver reported
/// (bounded, so a long driver text never reaches a caller whole). The driver's errors name
/// the failed step, never the connection string.
fn unavailable<E: std::fmt::Display>(cause: E) -> String {
    const CAUSE_CHARS: usize = 400;
    let cause: String = cause.to_string().chars().take(CAUSE_CHARS).collect();
    format!("PROFILE_UNSUPPORTED: the source cannot be read: {cause}")
}

fn count(value: i64) -> u64 {
    value.max(0) as u64
}

/// Run one aggregate statement whose result row is `(COUNT(*), COUNT(col),
/// text MIN, text MAX)`.
pub async fn read_profile_aggregate(
    address: &SqlAddress,
    statement: &str,
    timeout: Duration,
) -> Result<ProfileAggregate, String> {
    use sqlx::Row;
    if is_postgres(address.dsn()) {
        let pool = address
            .check()
            .map_err(unavailable)?
            .postgres_pool(1, timeout)
            .await
            .map_err(unavailable)?;
        let read = sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
            .fetch_one(&pool)
            .await;
        pool.close().await;
        let row = read.map_err(unavailable)?;
        return Ok(ProfileAggregate {
            rows: count(row.try_get::<i64, _>(0).map_err(unavailable)?),
            non_null: count(row.try_get::<i64, _>(1).map_err(unavailable)?),
            min: row.try_get(2).map_err(unavailable)?,
            max: row.try_get(3).map_err(unavailable)?,
        });
    }
    if is_mysql(address.dsn()) {
        let pool = address
            .check()
            .map_err(unavailable)?
            .mysql_pool(1, timeout)
            .await
            .map_err(unavailable)?;
        let read = sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
            .fetch_one(&pool)
            .await;
        pool.close().await;
        let row = read.map_err(unavailable)?;
        return Ok(ProfileAggregate {
            rows: count(row.try_get::<i64, _>(0).map_err(unavailable)?),
            non_null: count(row.try_get::<i64, _>(1).map_err(unavailable)?),
            min: row.try_get(2).map_err(unavailable)?,
            max: row.try_get(3).map_err(unavailable)?,
        });
    }
    Err("PROFILE_UNSUPPORTED: the source has no aggregate pushdown".to_string())
}

/// Run one sample statement whose rows hold one text-cast value each (`None` = SQL NULL).
pub async fn read_column_sample(
    address: &SqlAddress,
    statement: &str,
    timeout: Duration,
) -> Result<Vec<Option<String>>, String> {
    use sqlx::Row;
    if is_postgres(address.dsn()) {
        let pool = address
            .check()
            .map_err(unavailable)?
            .postgres_pool(1, timeout)
            .await
            .map_err(unavailable)?;
        let read = sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
            .fetch_all(&pool)
            .await;
        pool.close().await;
        return read
            .map_err(unavailable)?
            .iter()
            .map(|row| row.try_get::<Option<String>, _>(0).map_err(unavailable))
            .collect();
    }
    if is_mysql(address.dsn()) {
        let pool = address
            .check()
            .map_err(unavailable)?
            .mysql_pool(1, timeout)
            .await
            .map_err(unavailable)?;
        let read = sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
            .fetch_all(&pool)
            .await;
        pool.close().await;
        return read
            .map_err(unavailable)?
            .iter()
            .map(|row| row.try_get::<Option<String>, _>(0).map_err(unavailable))
            .collect();
    }
    Err("PROFILE_UNSUPPORTED: the source cannot be sampled".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_federation_foreign_sources::federation_ssrf::OutboundAllow;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R761.3
    #[tokio::test]
    async fn a_source_without_pushdown_refuses_unsupported() {
        let timeout = Duration::from_millis(50);
        let address = SqlAddress::new("http://x.example.test/r", OutboundAllow::default());
        let refused = read_profile_aggregate(&address, "SELECT 1", timeout)
            .await
            .unwrap_err();
        assert!(refused.starts_with("PROFILE_UNSUPPORTED"));
        let refused = read_column_sample(&address, "SELECT 1", timeout)
            .await
            .unwrap_err();
        assert!(refused.starts_with("PROFILE_UNSUPPORTED"));
    }

    /// The rules run before every read: an address that is not allowed gets no connection.
    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[tokio::test]
    async fn a_profile_read_never_dials_an_address_that_is_not_allowed() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let timeout = Duration::from_millis(500);
        for scheme in ["postgres", "mysql"] {
            let dsn = format!("{scheme}://u@127.0.0.1:{port}/db");
            let address = SqlAddress::new(dsn, OutboundAllow::default());
            let aggregate = read_profile_aggregate(&address, "SELECT 1", timeout).await;
            assert!(aggregate.unwrap_err().contains("not allowed"));
            let sample = read_column_sample(&address, "SELECT 1", timeout).await;
            assert!(sample.unwrap_err().contains("not allowed"));
            assert!(listener.accept().is_err(), "{scheme} was dialled");
        }
    }
}
