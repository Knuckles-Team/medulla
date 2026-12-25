//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

// Helpers shared by several modules below: each file is declared once, here.
#[path = "common/as_request.rs"]
mod as_request;
#[path = "common/cache_mutation.rs"]
mod cache_mutation;
#[path = "common/commit_batch.rs"]
mod commit_batch;
#[path = "common/numeric_assertions.rs"]
mod numeric_assertions;
#[path = "common/query_rows.rs"]
mod query_rows;

#[path = "analytics_through_uql.rs"]
mod analytics_through_uql;
#[path = "arrow_export.rs"]
mod arrow_export;
#[path = "characterization.rs"]
mod characterization;
#[path = "compat.rs"]
mod compat;
#[path = "constraint.rs"]
mod constraint;
#[path = "cross_modal_analytics.rs"]
mod cross_modal_analytics;
#[path = "exec_sql.rs"]
mod exec_sql;
#[path = "functions.rs"]
mod functions;
#[path = "governed_read.rs"]
mod governed_read;
#[path = "iceberg_federation_scan.rs"]
mod iceberg_federation_scan;
#[path = "index.rs"]
mod index;
#[path = "joins_udfs.rs"]
mod joins_udfs;
#[path = "kvcache_invalidation.rs"]
mod kvcache_invalidation;
#[path = "matview.rs"]
mod matview;
#[path = "matview_incremental.rs"]
mod matview_incremental;
#[path = "matview_oracle.rs"]
mod matview_oracle;
#[path = "numeric_udfs.rs"]
mod numeric_udfs;
#[path = "pg_arrays_ranges.rs"]
mod pg_arrays_ranges;
#[path = "plpgsql.rs"]
mod plpgsql;
#[path = "pushdown.rs"]
mod pushdown;
#[path = "result_decoder.rs"]
mod result_decoder;
#[path = "schema_migrations.rs"]
mod schema_migrations;
#[path = "sequence.rs"]
mod sequence;
#[path = "series_window_udfs.rs"]
mod series_window_udfs;
#[path = "spike_current_thread.rs"]
mod spike_current_thread;
#[path = "sql_context_cache_invalidation.rs"]
mod sql_context_cache_invalidation;
#[path = "sql_pgq.rs"]
mod sql_pgq;
#[path = "sql_pgq_catalog.rs"]
mod sql_pgq_catalog;
#[path = "trigger.rs"]
mod trigger;
#[path = "user_tables.rs"]
mod user_tables;
#[path = "window_functions.rs"]
mod window_functions;
