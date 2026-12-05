//! Shared server and feature-gated imports for private analytics-job modules.

#[cfg(feature = "program-optimization")]
pub use medulla_modality::{Classification, OpaqueRef, PolicyEnvelope};
#[cfg(feature = "program-optimization")]
pub use medulla_program::{
    NativeCompiler, OptimizationRequest, ProgramModality, ProgramRevisionIdentity,
};

pub use medulla_isolation::isolation::AccessLevel;
pub use medulla_protocol_types::protocol::Method;
pub use medulla_protocol_types_result_contract::support_04::Response;
pub use medulla_protocol_types_result_contract::support_04::ResultPayload;
pub use medulla_server_api::state::ServerState;
pub use medulla_server_auth::access::check_graph_access;
