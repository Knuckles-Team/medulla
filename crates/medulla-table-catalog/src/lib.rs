//! medulla-table-catalog: the catalog objects of the user-table store, split from
//! medulla-table-store — SQL/PGQ property graphs, materialized views and their
//! incremental programs, embedding bindings and column advice, ANN and scalar index
//! plans, the staged transaction ops, and the owner-file catalog functions (layout,
//! schema lookup and side catalogs, schema migrations, the secondary-index directory), and the
//! commit footprints a transaction validates against.
//!
//! Layer L4 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "sql")]
pub mod ann_plan;
#[cfg(feature = "sql")]
pub mod column_advice;
#[cfg(feature = "sql")]
pub mod embedding_binding;
#[cfg(feature = "sql")]
pub mod entries;
#[cfg(feature = "sql")]
pub mod index_plan;
#[cfg(feature = "sql")]
pub mod layout;
#[cfg(feature = "sql")]
pub mod matview;
#[cfg(feature = "sql")]
pub mod matview_incremental;
#[cfg(feature = "sql")]
pub mod migration;
#[cfg(feature = "sql")]
pub mod occ;
#[cfg(feature = "sql")]
pub mod property_graph;
#[cfg(feature = "sql")]
pub mod row_log;
#[cfg(feature = "sql")]
pub mod secondary;
#[cfg(feature = "sql")]
pub mod txn;

#[cfg(feature = "sql")]
pub use ann_plan::{AnnIndexPlan, AnnMethod, HypertablePlan, VectorMetric};
#[cfg(feature = "sql")]
pub use column_advice::{
    admit_pinned, catalog_schema_revision, rank_columns, AdviceColumn, AdviceInput, AdvicePolicy,
    AdviceSettings, ColumnAdviceError, ColumnUsageCounters, UsageObservation,
};
#[cfg(feature = "sql")]
pub use embedding_binding::{
    catalog_key as embedding_binding_catalog_key, decode_binding, default_target_column,
    encode_binding, is_embeddable, model_digest, prepare_catalog_write, validate_binding,
    AdviceEligibility, AdviceReceipt, BindingRequest, BindingState, ColumnVectorAdvice,
    EmbeddingBinding, Maintenance, ModelRef, SourceSelector, StampedVector, TargetVector,
    EMBEDDING_BINDING_SCHEMA_VERSION, EMBEDDING_TARGET_SUFFIX, MAX_EMBEDDING_BINDINGS_PER_TABLE,
    MAX_EMBEDDING_DIM,
};
#[cfg(feature = "sql")]
pub use index_plan::{IndexColumnPlan, IndexPlan};
#[cfg(feature = "sql")]
pub use matview::{
    create_matview_txn, drop_matview_txn, refresh_matview_txn, MatViewSpec, MATVIEW_EXISTS,
    MATVIEW_UNKNOWN,
};
#[cfg(feature = "sql")]
pub use property_graph::{
    decode_property_graph, decode_property_graph_catalog_record, AlterElementAction,
    AlterPropertyGraphAction, CanonicalCatalogName, DropBehavior, EdgeEndpoint,
    EdgeTableDefinition, ElementKeyResolution, ElementKind, EndpointResolution, GraphOwner,
    LabelDefinition, PropertyDefinition, PropertyGraphCatalog, PropertyGraphCatalogRecord,
    PropertyGraphDefinition, PropertyGraphDependency, PropertyGraphGrantee, PropertyGraphObjectId,
    PropertyGraphOwner, PropertyGraphPrivilegeOperation, PropertyGraphPrivilegeStatement,
    PropertyGraphStatement, PropertySet, RelationCatalogSnapshot, RelationKind, RelationObjectId,
    ResolvedColumnDependency, SqlIdentifier, SqlName, VertexTableDefinition,
    MAX_PROPERTY_GRAPH_CATALOG_RECORD_BYTES, PROPERTY_GRAPH_CATALOG_SCHEMA_VERSION,
    PROPERTY_GRAPH_SCHEMA_VERSION,
};
#[cfg(feature = "sql")]
pub use txn::{IndexCatalogTxnOp, PropertyGraphTxnOp, TableTxn, TxnOp};
