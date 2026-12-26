//! Owner-table declarations moved from medulla-storage's owner registry: the
//! branch registry table definition and the observe-startup report table.

#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod branch_registry;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R077.3)
pub mod graph_source_bindings;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod observe_startup;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R077.3)
pub mod retrieval_state;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R077.3)
pub mod scheduler_config;
