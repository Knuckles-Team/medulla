//! Layer: kernels.
//! Graph-native LM programs and governed self-improvement.
//!
//! `medulla-program` provides a clean-room, DSPy-concept-compatible substrate whose
//! durable state is native to medulla. It deliberately contains no HTTP
//! client, provider SDK, LiteLLM bridge, secret resolution, disk cache, dynamic
//! code execution, or second mutation authority. Model-driven optimizers use the
//! injected [`ModelTransport`] contract; durable promotion must use the engine's
//! existing [`medulla_types::ChangeEnvelope`] / `MutationBatch` authority.

mod commit;
mod contracts;
pub mod corpus;
mod evidence;
pub mod optimize;
mod optimizer;
mod plan;
mod transport;

pub use commit::*;
pub use contracts::*;
pub use evidence::{
    check_front_inputs, check_held_out_split, independent_case_count, program_held_out_evidence,
    FrontRefusal, HeldOutRefusal, HELD_OUT_SET_DIGEST_DOMAIN,
};
pub use optimize::*;
pub use optimizer::*;
pub use plan::*;
pub use transport::*;
