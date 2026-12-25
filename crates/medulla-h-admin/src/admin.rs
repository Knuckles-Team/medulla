#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod cluster;
/// The release of an engine on a restored store.
#[cfg(feature = "redb")]
mod release_hold;
#[cfg(test)]
mod workflow_registry_tests;
// Declared in every build -- the dispatch arm that reaches it carries no cfg;
// each op refuses by name in a build without its durable substrates.
// `pub(crate)` so the projection worker shares the admin re-projection path.
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod connector_pack;

pub use cluster::try_handle;
pub use connector_pack::handle_connector_pack;
pub use connector_pack::release_approval::{
    activate_held_release, awaited_request, bind_held_release, reject_held_release,
    require_release_requester,
};
