//! Layer: handlers.
//! medulla-handler-work-items: The methods of work items: submit, claim, lease, delegate, complete and read.
//! Budget: 15,000 lines of Rust.

/// / MEDULLA-UNIFIED-DATA-PLANE-R700.3: served governed actions.
#[allow(missing_docs)]
pub mod action;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "statechart")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_lifecycle_statechart;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod delegation;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
/// / MEDULLA-FEDERATED-QUERY-R085.2: the served `ApproveSourceQuery` admission.
#[cfg(feature = "federation-sql")]
pub mod source_query_approval;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod work_item;
/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod work_item_read;
