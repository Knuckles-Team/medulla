//! Modules moved here from `medulla_server::dispatch::request_boundary` (hard cutover, no re-exports).

use super::*;

/// Bounded MessagePack and AST source preflight a request passes before any decoder sees it.
pub mod preflight;
/// The bounded decoder of a screen observation.
pub mod screen;
