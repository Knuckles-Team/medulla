//! Modules moved here from `medulla_server::dispatch` (hard cutover, no re-exports).

// GENERATED-USES: the imports the former dispatch root carried; child modules reach them through `use super::*`.

use std::sync::Arc;
use tokio::sync::RwLock;

use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
#[cfg(feature = "raft")]
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_auth::access::check_graph_access;
#[cfg(feature = "raft")]
use medulla_server_auth::auth::verify_multisig_mutation_signatures;
#[cfg(feature = "raft")]
use medulla_server_auth::auth::verify_register_identity_signature;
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
#[cfg(feature = "raft")]
use medulla_protocol_types::protocol::Request;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod consensus;
