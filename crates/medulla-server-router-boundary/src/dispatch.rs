//! Arms of the served dispatch: the request-boundary checks and the router arms that the router crate composes.
// MEDULLA-CONTRACT-R076.3 (row-36 missing-import merge): the routed root's use
// block. VerifiedRequestContext lives in medulla-server-request-context::
// authority_context and CarrierAuthority / GraphReadAuthority in ::carrier since
// the row-19 split.
// GENERATED-USES: the imports the former dispatch root carried; child modules reach them through `use super::*`.
use std::ops::ControlFlow;
use std::sync::Arc;
use tokio::sync::RwLock;

use medulla_server_auth::access::is_admin_authz_action;
use medulla_server_auth::access::require_admin_capability;
use medulla_server_request_context::carrier::CarrierAuthority;
#[cfg(feature = "cost")]
use medulla_server_request_context::carrier::GraphReadAuthority;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
// Only the ast-gated ParseFiles handler offloads to the blocking pool here; the
// graph-op off-lock sites live in handlers/graph_ops.rs.
use medulla_protocol_contracts::support_04::Response;
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Request;
#[cfg(feature = "ast")]
use medulla_server_api::compute::compute_off_lock;
use medulla_server_api::state::ServerState;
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
#[allow(missing_docs)]
// docs pending: moved facade module (doc-fill lane removes this)
// EH-408 / EH-409: stored telemetry -> ontology-bound facts. Needs the
// observability store (`obs`) and the schema reasoner (`shacl`).
#[cfg(all(feature = "obs", feature = "shacl"))]
pub mod telemetry;
