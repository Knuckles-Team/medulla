//! Arms of the served dispatch: the request-boundary checks and the router arms that the router crate composes.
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
