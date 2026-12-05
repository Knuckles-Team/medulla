//! Arms of the served dispatch: the request-boundary checks and the router arms that the router crate composes.
// MEDULLA-CONTRACT-R076.3 (row-36 missing-import merge): the routed root's use
// block. VerifiedRequestContext lives in medulla-server-api-knob-config::
// authority_context and CarrierAuthority / GraphReadAuthority in ::carrier since
// the row-19 split.
// GENERATED-USES: the imports the former dispatch root carried; child modules reach them through `use super::*`.
use std::ops::ControlFlow;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::info;

use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_auth::access::check_graph_access;
use medulla_server_auth::access::is_admin_authz_action;
use medulla_server_auth::access::require_admin_capability;
// Only the ast-gated ParseFiles handler offloads to the blocking pool here; the
// graph-op off-lock sites live in handlers/graph_ops.rs.
#[cfg(feature = "ast")]
use medulla_server_api::compute::compute_off_lock;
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
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::{timed_write, ServerState};
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)

pub mod request_boundary;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod router;
// MEDULLA-UNIFIED-DATA-PLANE-R760.3: the five served incident methods over the
// incident authority of `medulla-stream`.
#[cfg(any(feature = "obs", feature = "stream"))]
pub mod incident;
// MEDULLA-UNIFIED-DATA-PLANE-R762.3: the served quality rule write.
pub mod quality;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
// EH-408 / EH-409: stored telemetry -> ontology-bound facts. Needs the
// observability store (`obs`) and the schema reasoner (`shacl`).
#[cfg(all(feature = "obs", feature = "shacl"))]
pub mod telemetry;
