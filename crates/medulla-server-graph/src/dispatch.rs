//! Modules moved here from `medulla_server::dispatch` (hard cutover, no re-exports).

// GENERATED-USES: the imports the former dispatch root carried; child modules reach them through `use super::*`.

use std::sync::Arc;
#[cfg(feature = "ast")]
use std::sync::OnceLock;
use tokio::sync::RwLock;

use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
#[cfg(any(
    feature = "blob",
    feature = "knowledge-batch",
    feature = "redb",
    feature = "security",
    feature = "tsdb"
))]
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_auth::access::check_caller_is_known;
use medulla_server_auth::access::check_graph_access;
use medulla_server_auth::access::requires_write;
// Only the ast-gated ParseFiles handler offloads to the blocking pool here; the
// graph-op off-lock sites live in handlers/graph_ops.rs.
// NOT `#[cfg(feature = "redb")]`: `server::persistence` is an unconditional module
// (server/mod.rs) and three ungated signatures below -- `reconcile_existing_graph_create`,
// `read_committed_graph_version`, `reconcile_missing_graph_delete` -- name this trait
// unqualified. Gating the import broke every build without `redb`
// (`--no-default-features --features server`) with E0405 while the default full build,
// which enables `redb`, stayed green. See plans/complex/lane-reports/WD10-R-DISPATCH.md.
use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Request;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
#[cfg(feature = "redb")]
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod change_envelope;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod change_envelope_draft;
#[cfg(all(feature = "redb", feature = "blob", feature = "ast"))]
pub mod changeset_lifecycle;
pub mod credential_receipt;
#[allow(missing_docs)]
pub mod dashboard;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod glossary;
#[allow(missing_docs)]
pub mod graph_client;
#[allow(missing_docs)]
pub mod graph_pipeline;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod policy_evolution;
#[cfg(feature = "sparql-http")]
pub mod rdf_stage;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod shared;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod sparql_update;
#[allow(missing_docs)]
pub mod stewardship;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod request_boundary;
