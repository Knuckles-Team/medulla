//! FO-15 target capability rows for the OQ-2 external platforms.
//!
//! These are design targets, not runtime advertisements. A source must have a
//! verified registration probe and a bound driver before its effective
//! `SourceCapabilities` can claim pushdown. Until then the source builder fails
//! closed, including through the optimizer and the naive oracle path.

use medulla_query_types::wire::{ForeignCypherBackend, ForeignSourceSpec};

/// How a source is permitted to participate in a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Oq2ReadMode {
    Interactive,
    CompletedBatchOnly,
}

/// The FO-15 rows from federation design §3. `true` describes a future
/// provider-side operation, not an operation the current executable can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Oq2TargetCapabilities {
    pub read_mode: Oq2ReadMode,
    pub projection: bool,
    pub exact_filters: bool,
    pub limit_offset: bool,
    pub order: bool,
    pub aggregates: bool,
    pub same_source_joins: bool,
    pub batched_key_lookup: bool,
    pub full_fetch: bool,
    pub statistics_probe: bool,
}

const INTERACTIVE: Oq2TargetCapabilities = Oq2TargetCapabilities {
    read_mode: Oq2ReadMode::Interactive,
    projection: true,
    exact_filters: true,
    limit_offset: true,
    order: true,
    aggregates: true,
    same_source_joins: true,
    batched_key_lookup: true,
    full_fetch: true,
    statistics_probe: true,
};

const COMPLETED_BATCH: Oq2TargetCapabilities = Oq2TargetCapabilities {
    read_mode: Oq2ReadMode::CompletedBatchOnly,
    projection: false,
    exact_filters: false,
    limit_offset: false,
    order: false,
    aggregates: false,
    same_source_joins: false,
    batched_key_lookup: false,
    full_fetch: true,
    statistics_probe: false,
};

/// Return the target row for an OQ-2 spec. The Cypher
/// source (AGE) shares the interactive design row.
pub fn target_capabilities(spec: &ForeignSourceSpec) -> Option<Oq2TargetCapabilities> {
    match spec {
        ForeignSourceSpec::Trino { .. } | ForeignSourceSpec::Cypher { .. } => Some(INTERACTIVE),
        ForeignSourceSpec::SparkBatch { .. } => Some(COMPLETED_BATCH),
        _ => None,
    }
}

/// Stable, credential-free kind label for traces and unsupported-driver errors.
pub fn kind(spec: &ForeignSourceSpec) -> Option<&'static str> {
    match spec {
        ForeignSourceSpec::Trino { .. } => Some("trino"),
        ForeignSourceSpec::Cypher {
            backend: ForeignCypherBackend::Age,
            ..
        } => Some("age"),
        ForeignSourceSpec::SparkBatch { .. } => Some("spark-batch"),
        ForeignSourceSpec::Api { .. } => Some("api"),
        ForeignSourceSpec::Mcp { .. } => Some("mcp"),
        ForeignSourceSpec::A2a { .. } => Some("a2a"),
        ForeignSourceSpec::EventStream { .. } => Some("event-stream"),
        ForeignSourceSpec::GraphQl { .. } => Some("graphql"),
        ForeignSourceSpec::BrainGuarded { .. } => Some("brain-guarded"),
        ForeignSourceSpec::Metastore { .. } => Some("metastore"),
        ForeignSourceSpec::RemoteEngine { .. }
        | ForeignSourceSpec::HttpJson { .. }
        | ForeignSourceSpec::Sql { .. }
        | ForeignSourceSpec::SqliteFile { .. }
        | ForeignSourceSpec::Warehouse { .. }
        | ForeignSourceSpec::ClickHouse { .. }
        | ForeignSourceSpec::Named { .. } => None,
    }
}

